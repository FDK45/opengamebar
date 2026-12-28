//! Who is talking in Discord, from the Discord program on this computer (local RPC, read only).
//! https://docs.discord.com/developers/topics/rpc
//! The user turns it on and confirms it in Discord. Until Discord approves OpenGameBar for
//! everyone, this works only for the accounts on the tester list of the application.
use crate::config::random_token;
use crate::links::{Link, Status};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Public number of the application OpenGameBar, no secret
const APP: &str = "1587059995835506760";
const REDIRECT: &str = "opengamebar%3A%2F%2Fauth";
const SCOPES: [&str; 2] = ["rpc", "rpc.voice.read"];
/// Everything that is followed in the channel the user is in
const IN_CHANNEL: [&str; 5] = ["VOICE_STATE_CREATE", "VOICE_STATE_UPDATE", "VOICE_STATE_DELETE", "SPEAKING_START", "SPEAKING_STOP"];
const ANSWER: Duration = Duration::from_secs(10);
/// How long the question in Discord may stay open
const DECISION: Duration = Duration::from_secs(300);

/// The connection to Discord. Reading must not block: nothing there yet is `WouldBlock`.
pub trait Line: Read + Write + Send {}
impl<T: Read + Write + Send> Line for T {}

#[derive(PartialEq, Debug)]
pub enum Trouble {
    /// Discord is not running, or the connection broke
    Gone,
    /// the user or Discord said no
    Refused,
    /// the access is no longer valid
    Expired,
    /// Discord does not give access without asking the user, or could not just now
    Unasked,
}

impl From<Error> for Trouble {
    fn from(_: Error) -> Self {
        Trouble::Gone
    }
}

struct Person {
    name: String,
    /// muted by the user, so not heard
    muted: bool,
}

pub struct Client {
    line: Box<dyn Line>,
    inbox: Vec<u8>,
    me: String,
    mic_muted: bool,
    deaf: bool,
    channel: Option<String>,
    moved: bool,
    people: BTreeMap<String, Person>,
    speaking: BTreeSet<String>,
}

impl Client {
    pub fn new(line: Box<dyn Line>) -> std::result::Result<Self, Trouble> {
        let (people, speaking) = Default::default();
        let mut client = Client { line, inbox: Vec::new(), me: String::new(), mic_muted: false, deaf: false, channel: None, moved: true, people, speaking };
        client.send(0, &json!({ "v": 1, "client_id": APP }))?;
        let ready = client.wait(ANSWER, &mut || true, |m| m["evt"] == "READY")?;
        client.me = ready["data"]["user"]["id"].as_str().unwrap_or_default().into();
        Ok(client)
    }

    fn send(&mut self, kind: u32, message: &Value) -> Result<()> {
        let text = message.to_string();
        let mut data = [kind.to_le_bytes(), (text.len() as u32).to_le_bytes()].concat();
        data.extend(text.as_bytes());
        self.line.write_all(&data)
    }

    /// The next complete message, if there is one
    fn receive(&mut self) -> Result<Option<Value>> {
        loop {
            if self.inbox.len() >= 8 {
                let number = |at: usize| u32::from_le_bytes(self.inbox[at..at + 4].try_into().unwrap());
                let (kind, end) = (number(0), 8 + number(4) as usize);
                if end > 16 << 20 {
                    return Err(ErrorKind::InvalidData.into());
                }
                if self.inbox.len() >= end {
                    let message: Value = serde_json::from_slice(&self.inbox[8..end])?;
                    self.inbox.drain(..end);
                    match kind {
                        1 => return Ok(Some(message)),
                        2 => return Err(ErrorKind::ConnectionAborted.into()),
                        3 => self.send(4, &message)?,
                        _ => {}
                    }
                    continue;
                }
            }
            let mut part = [0; 4096];
            match self.line.read(&mut part) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.inbox.extend(&part[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Ok(None),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    fn wait(&mut self, limit: Duration, wanted: &mut dyn FnMut() -> bool, found: impl Fn(&Value) -> bool) -> Result<Value> {
        let start = Instant::now();
        while start.elapsed() < limit && wanted() {
            match self.receive()? {
                Some(m) if found(&m) => return Ok(m),
                Some(m) => self.event(&m),
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        Err(ErrorKind::TimedOut.into())
    }

    /// Outer result: connection, inner: answer or error number
    fn ask(&mut self, command: &str, event: Option<&str>, args: Value, limit: Duration, wanted: &mut dyn FnMut() -> bool) -> Result<std::result::Result<Value, i64>> {
        let nonce = random_token();
        let mut message = json!({ "nonce": nonce, "cmd": command, "args": args });
        if let Some(event) = event {
            message["evt"] = event.into();
        }
        self.send(1, &message)?;
        let mut answer = self.wait(limit, wanted, |m| m["nonce"] == nonce.as_str())?;
        Ok(if answer["evt"] == "ERROR" { Err(answer["data"]["code"].as_i64().unwrap_or(0)) } else { Ok(answer["data"].take()) })
    }

    fn quick(&mut self, command: &str, event: Option<&str>, args: Value) -> Result<std::result::Result<Value, i64>> {
        self.ask(command, event, args, ANSWER, &mut || true)
    }

    /// Returns the code for the access and the proof that belongs to it. Whoever has agreed before is
    /// not asked again. `may_ask`: otherwise Discord shows its question
    fn authorize(&mut self, may_ask: bool, wanted: &mut dyn FnMut() -> bool) -> std::result::Result<(String, String), Trouble> {
        let proof = random_token() + &random_token();
        let mut args = json!({ "client_id": APP, "scopes": SCOPES, "code_challenge": base64url(&sha256(proof.as_bytes())), "code_challenge_method": "S256" });
        args["prompt"] = "none".into();
        let mut answer = self.quick("AUTHORIZE", None, args.clone())?;
        if answer.is_err() {
            if !may_ask {
                return Err(Trouble::Unasked);
            }
            args["prompt"] = "consent".into();
            answer = self.ask("AUTHORIZE", None, args, DECISION, wanted).map_err(|e| match e.kind() {
                // nobody answered: asking again and again would be a nuisance
                ErrorKind::TimedOut => Trouble::Refused,
                _ => Trouble::Gone,
            })?;
        }
        let code = answer.ok().and_then(|a| a["code"].as_str().map(String::from)).ok_or(Trouble::Refused)?;
        Ok((code, proof))
    }

    pub fn log_in(&mut self, access: &str) -> std::result::Result<(), Trouble> {
        let answer = self.quick("AUTHENTICATE", None, json!({ "access_token": access }))?.map_err(|_| Trouble::Expired)?;
        if let Some(id) = answer["user"]["id"].as_str() {
            self.me = id.into();
        }
        let settings = self.quick("GET_VOICE_SETTINGS", None, json!({}))?.map_err(|_| Trouble::Refused)?;
        self.settings(&settings);
        for event in ["VOICE_SETTINGS_UPDATE", "VOICE_CHANNEL_SELECT"] {
            self.quick("SUBSCRIBE", Some(event), json!({}))?.map_err(|_| Trouble::Refused)?;
        }
        Ok(())
    }

    fn settings(&mut self, data: &Value) {
        // an update may name only what has changed
        self.mic_muted = data["mute"].as_bool().unwrap_or(self.mic_muted);
        self.deaf = data["deaf"].as_bool().unwrap_or(self.deaf);
    }

    fn person(&mut self, data: &Value) {
        let user = &data["user"];
        let Some(id) = user["id"].as_str() else { return };
        let name = [&data["nick"], &user["global_name"], &user["username"]].into_iter().filter_map(Value::as_str).find(|n| !n.is_empty()).unwrap_or("?");
        self.people.insert(id.into(), Person { name: name.into(), muted: data["mute"] == true });
    }

    fn event(&mut self, message: &Value) {
        let data = &message["data"];
        let user = || data["user_id"].as_str().map(String::from);
        match message["evt"].as_str().unwrap_or_default() {
            "VOICE_SETTINGS_UPDATE" => self.settings(data),
            "VOICE_CHANNEL_SELECT" => self.moved = true,
            "VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE" => self.person(data),
            "VOICE_STATE_DELETE" => {
                let id = data["user"]["id"].as_str().unwrap_or_default();
                self.people.remove(id);
                self.speaking.remove(id);
            }
            "SPEAKING_START" => self.speaking.extend(user()),
            "SPEAKING_STOP" => {
                self.speaking.remove(&user().unwrap_or_default());
            }
            _ => {}
        }
    }

    /// Follows the user into the channel they are in now.
    fn enter(&mut self) -> Result<()> {
        if let Some(old) = self.channel.take() {
            for event in IN_CHANNEL {
                let _ = self.quick("UNSUBSCRIBE", Some(event), json!({ "channel_id": old }))?;
            }
        }
        self.moved = false;
        self.people.clear();
        self.speaking.clear();
        let now = self.quick("GET_SELECTED_VOICE_CHANNEL", None, json!({}))?.unwrap_or_default();
        let Some(id) = now["id"].as_str() else { return Ok(()) };
        self.channel = Some(id.into());
        for event in IN_CHANNEL {
            let _ = self.quick("SUBSCRIBE", Some(event), json!({ "channel_id": id }))?;
        }
        // only now, so that nobody who joined in between is missing
        let now = self.quick("GET_SELECTED_VOICE_CHANNEL", None, json!({}))?.unwrap_or_default();
        if now["id"] == id {
            now["voice_states"].as_array().into_iter().flatten().for_each(|state| self.person(state));
        }
        Ok(())
    }

    /// Takes in everything that has happened since the last time.
    pub fn read(&mut self) -> Result<Link> {
        while let Some(message) = self.receive()? {
            self.event(&message);
        }
        if self.moved {
            self.enter()?;
        }
        Ok(self.link())
    }

    fn link(&self) -> Link {
        if self.channel.is_none() {
            return Link::NoChannel;
        }
        // whoever has turned the sound off is not heard either
        let mic_muted = self.mic_muted || self.deaf;
        let others = || self.people.iter().filter(|(id, _)| **id != self.me);
        let talking = others().filter(|(id, p)| self.speaking.contains(*id) && !p.muted).map(|(_, p)| p.name.clone()).collect();
        Link::Online(Status { mic_muted, sound_muted: self.deaf, i_talk: self.speaking.contains(&self.me) && !mic_muted, talking, alone: others().next().is_none() })
    }
}

/// The permission the user has given. It is only kept in memory: Discord remembers that the user
/// agreed and gives a new one at the next start.
#[derive(serde::Deserialize, Clone, PartialEq, Debug)]
struct Access {
    access: String,
    refresh: String,
    /// seconds since 1970
    until: u64,
}

static ACCESS: Mutex<Option<Access>> = Mutex::new(None);

fn access() -> std::sync::MutexGuard<'static, Option<Access>> {
    ACCESS.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Version 0.16.0 wrote the access into a file. Takes it from there and deletes the file.
pub fn take_old() {
    let file = crate::config::folder().join("discord.json");
    if let Ok(data) = std::fs::read(&file) {
        *access() = serde_json::from_slice(&data).ok();
        let _ = std::fs::remove_file(file);
    }
}

impl Access {
    /// The answer of Discord to a request for access
    fn from(answer: &Value) -> Option<Self> {
        let text = |key: &str| answer[key].as_str().filter(|t| plain(t)).map(String::from);
        Some(Access { access: text("access_token")?, refresh: text("refresh_token")?, until: now() + answer["expires_in"].as_u64()? })
    }
}

/// Only what may stand in a form as it is
fn plain(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~".contains(c))
}

/// Sends a form to Discord: the last part of the address and the content.
type Post<'a> = &'a dyn Fn(&str, &str) -> Option<Value>;

fn post(what: &str, form: &str) -> Option<Value> {
    serde_json::from_str(&crate::update::post(&format!("https://discord.com/api/oauth2/{what}"), form)?).ok()
}

/// Logs in with the access from before. Without one, or if it no longer counts, Discord gives a new one.
fn open(
    line: Box<dyn Line>,
    saved: Option<Access>,
    may_ask: bool,
    wanted: &mut dyn FnMut() -> bool,
    post: Post,
    keep: &dyn Fn(&Access),
) -> std::result::Result<(Client, Access), Trouble> {
    let mut client = Client::new(line)?;
    if let Some(old) = saved {
        if old.until > now() + 86_400 {
            match client.log_in(&old.access) {
                Ok(()) => return Ok((client, old)),
                Err(Trouble::Expired) => {}
                Err(other) => return Err(other),
            }
        }
        let answer = post("token", &format!("client_id={APP}&grant_type=refresh_token&refresh_token={}", old.refresh)).ok_or(Trouble::Gone)?;
        if let Some(new) = Access::from(&answer) {
            // the old one is used up, so this has to be kept whatever happens next
            keep(&new);
            client.log_in(&new.access)?;
            return Ok((client, new));
        }
        if answer["error"] != "invalid_grant" {
            return Err(Trouble::Gone);
        }
    }
    let (code, proof) = client.authorize(may_ask, wanted)?;
    if !plain(&code) {
        return Err(Trouble::Refused);
    }
    let answer = post("token", &format!("client_id={APP}&grant_type=authorization_code&code={code}&redirect_uri={REDIRECT}&code_verifier={proof}")).ok_or(Trouble::Gone)?;
    let new = Access::from(&answer).ok_or(Trouble::Refused)?;
    keep(&new);
    client.log_in(&new.access)?;
    Ok((client, new))
}

/// Connects to the running Discord. `may_ask`: the user has just asked for it, so Discord may show
/// its question. `wanted`: they have not changed their mind meanwhile
pub fn connect(may_ask: bool, wanted: &mut dyn FnMut() -> bool) -> std::result::Result<Client, Trouble> {
    let line = (0..10).find_map(pipe::open).ok_or(Trouble::Gone)?;
    let old = access().clone();
    let result = open(line, old, may_ask, wanted, &post, &|new| *access() = Some(new.clone()));
    if matches!(result, Err(Trouble::Expired)) {
        *access() = None;
    }
    result.map(|(client, _)| client)
}

/// Gives the permission back.
pub fn forget() {
    let old = access().take();
    if let Some(old) = old {
        let _ = post("token/revoke", &format!("client_id={APP}&token={}&token_type_hint=refresh_token", old.refresh));
    }
}

#[cfg(windows)]
mod pipe {
    use std::io::{Error, ErrorKind, Read, Result, Write};
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, System::Pipes::PeekNamedPipe};

    struct Pipe(std::fs::File);

    impl Read for Pipe {
        /// A waiting read would also hold up writing, so it only starts when something is there.
        fn read(&mut self, to: &mut [u8]) -> Result<usize> {
            let mut there = 0;
            // SAFETY: the handle belongs to the open file, the number outlives the call
            unsafe { PeekNamedPipe(HANDLE(self.0.as_raw_handle()), None, 0, None, Some(&mut there), None) }.map_err(Error::from)?;
            if there == 0 {
                return Err(ErrorKind::WouldBlock.into());
            }
            self.0.read(to)
        }
    }

    impl Write for Pipe {
        fn write(&mut self, data: &[u8]) -> Result<usize> {
            self.0.write(data)
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    pub fn open(number: u32) -> Option<Box<dyn super::Line>> {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\?\pipe\discord-ipc-{number}")).ok()?;
        Some(Box::new(Pipe(file)))
    }
}

#[cfg(unix)]
mod pipe {
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::time::Duration;

    pub fn open(number: u32) -> Option<Box<dyn super::Line>> {
        let base = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().find_map(std::env::var_os).map_or("/tmp".into(), PathBuf::from);
        // directly, or inside the packages of Flatpak and Snap
        let stream = ["", "app/com.discordapp.Discord", "snap.discord"].iter().find_map(|sub| UnixStream::connect(base.join(sub).join(format!("discord-ipc-{number}"))).ok())?;
        stream.set_read_timeout(Some(Duration::from_millis(5))).ok()?;
        stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
        Some(Box::new(stream))
    }
}

fn base64url(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::new();
    for part in data.chunks(3) {
        let bits = part.iter().fold(0u32, |all, b| all << 8 | u32::from(*b)) << (8 * (3 - part.len()));
        (0..=part.len()).for_each(|i| text.push(LETTERS[(bits >> (18 - 6 * i) & 63) as usize] as char));
    }
    text
}

/// FIPS 180-4. Its constants are the first bits of the roots of the first prime numbers.
fn sha256(data: &[u8]) -> [u8; 32] {
    let primes: Vec<u64> = (2..312).filter(|n| (2..*n).all(|d| n % d != 0)).collect();
    // the largest whole r with r^power <= prime * 2^(32 * power); its low half are the bits after the point
    let root = |prime: u64, power: u32| {
        let goal = u128::from(prime) << (32 * power);
        let (mut low, mut high) = (0u128, 1u128 << 37);
        while high - low > 1 {
            let middle = (low + high) / 2;
            if middle.pow(power) <= goal { low = middle } else { high = middle }
        }
        low as u32
    };
    let k: Vec<u32> = primes.iter().take(64).map(|p| root(*p, 3)).collect();
    let mut hash: [u32; 8] = std::array::from_fn(|i| root(primes[i], 2));
    let mut text = data.to_vec();
    text.push(0x80);
    text.resize(text.len().next_multiple_of(64) + if text.len() % 64 > 56 { 64 } else { 0 } - 8, 0);
    text.extend((data.len() as u64 * 8).to_be_bytes());
    for block in text.chunks(64) {
        let mut w: Vec<u32> = block.chunks(4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).collect();
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let s0 = a.rotate_right(7) ^ a.rotate_right(18) ^ a >> 3;
            let s1 = b.rotate_right(17) ^ b.rotate_right(19) ^ b >> 10;
            w.push(w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1));
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = hash;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let one = h.wrapping_add(s1).wrapping_add(e & f ^ !e & g).wrapping_add(k[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let two = s0.wrapping_add(a & b ^ a & c ^ b & c);
            (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(one), c, b, a, one.wrapping_add(two));
        }
        for (all, new) in hash.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *all = all.wrapping_add(new);
        }
    }
    let mut result = [0; 32];
    result.chunks_mut(4).zip(hash).for_each(|(to, word)| to.copy_from_slice(&word.to_be_bytes()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc::{Receiver, Sender, channel};

    #[test]
    fn proof_as_in_the_standard() {
        let hex = |data: &[u8]| sha256(data).iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // more than one block, the example of FIPS 180-4
        assert_eq!(hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        // RFC 7636, appendix B
        assert_eq!(base64url(&sha256(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    /// Small replica of the Discord program. `yes`: the user agrees. Returns what was asked.
    fn fake(yes: bool, valid: &'static str, events: Receiver<Value>) -> (Box<dyn Line>, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let line = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        line.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        let (told, asked): (Sender<String>, _) = channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut writer = stream.try_clone().unwrap();
            let write = move |to: &mut TcpStream, message: Value| {
                let text = message.to_string();
                // in two pieces, as it may arrive
                let data = [&1u32.to_le_bytes()[..], &(text.len() as u32).to_le_bytes(), text.as_bytes()].concat();
                to.write_all(&data[..11]).and_then(|_| to.write_all(&data[11..]))
            };
            std::thread::spawn(move || {
                for event in events {
                    write(&mut writer, event).unwrap();
                }
            });
            let mut stream = stream;
            let mut channel = 0;
            loop {
                let mut head = [0; 8];
                if stream.read_exact(&mut head).is_err() {
                    return;
                }
                let mut body = vec![0; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
                stream.read_exact(&mut body).unwrap();
                let m: Value = serde_json::from_slice(&body).unwrap();
                let command = m["cmd"].as_str().unwrap_or("HELLO");
                let data = match command {
                    "HELLO" => {
                        write(&mut stream, json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "user": { "id": "1" } } })).unwrap();
                        continue;
                    }
                    "AUTHORIZE" => yes.then(|| json!({ "code": "c0de" })),
                    "AUTHENTICATE" => (m["args"]["access_token"] == valid).then(|| json!({ "user": { "id": "1" } })),
                    "GET_VOICE_SETTINGS" => Some(json!({ "mute": false, "deaf": false })),
                    "GET_SELECTED_VOICE_CHANNEL" => {
                        // the first time in none, later in a channel with Anna
                        channel += 1;
                        let states = json!([{ "nick": "Me", "user": { "id": "1" } }, { "nick": "Anna", "mute": false, "user": { "id": "2", "username": "a" } }]);
                        Some(if channel == 1 { Value::Null } else { json!({ "id": "77", "voice_states": states }) })
                    }
                    _ => Some(json!({})),
                };
                let _ = told.send(format!("{command} {}", m["evt"].as_str().unwrap_or_default()).trim().into());
                let answer = match data {
                    Some(data) => json!({ "cmd": command, "nonce": m["nonce"], "data": data }),
                    None => json!({ "cmd": command, "nonce": m["nonce"], "evt": "ERROR", "data": { "code": 4009 } }),
                };
                write(&mut stream, answer).unwrap();
            }
        });
        (Box::new(line), asked)
    }

    fn until(client: &mut Client, right: impl Fn(&Link) -> bool) {
        for _ in 0..400 {
            if right(&client.read().unwrap()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{:?}", client.link());
    }

    #[test]
    fn follows_the_user_into_the_channel() {
        let (say, events) = channel();
        let mut client = Client::new(fake(true, "good", events).0).unwrap();
        assert_eq!(client.log_in("wrong"), Err(Trouble::Expired));
        client.log_in("good").unwrap();
        assert_eq!(client.read().unwrap(), Link::NoChannel);
        let tell = |event: &str, data: Value| say.send(json!({ "cmd": "DISPATCH", "evt": event, "data": data })).unwrap();
        let talking = |names: &'static [&'static str]| move |link: &Link| link.status().is_some_and(|s| s.talking == names);

        tell("VOICE_CHANNEL_SELECT", json!({ "channel_id": "77" }));
        until(&mut client, |l| l.status().is_some_and(|s| !s.alone && s.talking.is_empty() && !s.i_talk));
        tell("SPEAKING_START", json!({ "user_id": "2" }));
        until(&mut client, talking(&["Anna"]));
        // someone new without a nickname
        tell("VOICE_STATE_CREATE", json!({ "nick": null, "user": { "id": "3", "global_name": "Ben", "username": "b" } }));
        tell("SPEAKING_START", json!({ "user_id": "3" }));
        until(&mut client, talking(&["Anna", "Ben"]));
        // muted by the user: then not talking as far as they are concerned
        tell("VOICE_STATE_UPDATE", json!({ "nick": "Anna", "mute": true, "user": { "id": "2" } }));
        until(&mut client, talking(&["Ben"]));
        tell("SPEAKING_START", json!({ "user_id": "1" }));
        until(&mut client, |l| l.status().is_some_and(|s| s.i_talk));
        tell("VOICE_SETTINGS_UPDATE", json!({ "mute": true }));
        until(&mut client, |l| l.status().is_some_and(|s| s.mic_muted && !s.i_talk && !s.sound_muted));
        for id in ["2", "3"] {
            tell("VOICE_STATE_DELETE", json!({ "user": { "id": id } }));
        }
        until(&mut client, |l| l.status().is_some_and(|s| s.alone && s.talking.is_empty()));
    }

    #[test]
    fn asks_the_user_only_when_needed() {
        let forms = std::cell::RefCell::new(Vec::new());
        let answers = |answer: Value| {
            let forms = &forms;
            move |_: &str, form: &str| {
                forms.borrow_mut().push(form.to_string());
                Some(answer.clone())
            }
        };
        let good = json!({ "access_token": "good", "refresh_token": "r2", "expires_in": 604_800 });
        let saved = |access: &str, until| Some(Access { access: access.into(), refresh: "r1".into(), until });
        let far = now() + 500_000;
        let ask = |yes, saved, may_ask, post: Post| {
            let (_say, events) = channel();
            let (line, asked) = fake(yes, "good", events);
            let result = open(line, saved, may_ask, &mut || true, post, &|_| ()).map(|(_, access)| access.refresh);
            (result, asked.try_iter().any(|a| a == "AUTHORIZE"))
        };
        let run = |yes, saved, post: Post| ask(yes, saved, true, post);
        assert_eq!(run(true, saved("good", far), &answers(good.clone())), (Ok("r1".into()), false));
        assert!(forms.borrow().is_empty(), "still valid, so nothing goes online");
        assert_eq!(run(true, saved("good", 0), &answers(good.clone())), (Ok("r2".into()), false));
        assert_eq!(run(true, saved("old", far), &answers(good.clone())), (Ok("r2".into()), false));
        assert!(forms.borrow().iter().all(|f| f.contains("grant_type=refresh_token&refresh_token=r1")));
        assert_eq!(run(true, None, &answers(good.clone())), (Ok("r2".into()), true));
        let last = forms.borrow().last().unwrap().clone();
        assert!(last.contains("code=c0de") && last.contains("code_verifier=") && !last.contains("secret"));
        assert_eq!(run(false, None, &answers(good)), (Err(Trouble::Refused), true));
        // at the start of the app nobody clicked: then Discord must not show its question
        assert_eq!(ask(false, None, false, &|_, _| None), (Err(Trouble::Unasked), true));
        // no network: the access is kept and nobody is asked
        assert_eq!(run(true, saved("good", 0), &|_, _| None), (Err(Trouble::Gone), false));
        assert_eq!(run(true, saved("good", 0), &answers(json!({ "message": "too many" }))), (Err(Trouble::Gone), false));
        assert_eq!(run(true, saved("good", 0), &answers(json!({ "error": "invalid_grant" }))), (Err(Trouble::Refused), true));
    }

    /// Prints no names, only how many people there are.
    #[test]
    #[ignore = "needs a running Discord"]
    fn real_discord() {
        let start = Instant::now();
        let mut client = connect(true, &mut || true).map_err(|t| format!("{t:?}")).unwrap();
        println!("connected after {:?}", start.elapsed());
        let mut last = String::new();
        while start.elapsed() < Duration::from_secs(25) {
            let link = client.read().unwrap();
            let text = link.status().map_or(format!("{link:?}"), |s| format!("{} talk, I talk {}, muted {}, alone {}", s.talking.len(), s.i_talk, s.mic_muted, s.alone));
            if text != last {
                println!("{:.1} s: {text}", start.elapsed().as_secs_f32());
                last = text;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        drop(client);
        // the next start of the app: nothing is saved, and nobody is asked
        *access() = None;
        let start = Instant::now();
        connect(false, &mut || true).map_err(|t| format!("{t:?}")).unwrap();
        println!("again after {:?}", start.elapsed());
        assert!(!crate::config::folder().join("discord.json").exists());
    }

    #[test]
    fn only_harmless_text_goes_into_a_form() {
        assert!(plain("aB9-_.~") && !plain("") && !plain("a&b") && !plain("a b"));
        assert_eq!(Access::from(&json!({ "access_token": "a&b", "refresh_token": "r", "expires_in": 1 })), None);
    }
}
