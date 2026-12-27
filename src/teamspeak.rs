//! Status from TeamSpeak 3 via the bundled ClientQuery interface (read only).
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Status {
    pub mic_muted: bool,
    pub sound_muted: bool,
    /// you are currently being transmitted
    pub i_talk: bool,
    /// names of the others who are talking right now
    pub talking: Vec<String>,
    /// nobody else is in the channel
    pub alone: bool,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub enum Link {
    /// no key stored
    #[default]
    NoKey,
    NotRunning,
    WrongKey,
    /// TeamSpeak is running but not connected to any server
    NoServer,
    Online(Status),
}

fn unescape(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            ('\\', Some('s')) => result.push(' '),
            ('\\', Some('p')) => result.push('|'),
            ('\\', Some(other @ ('\\' | '/'))) => result.push(other),
            ('\\', _) => {} // control characters
            _ => result.push(c),
        }
    }
    result
}

fn value<'a>(entry: &'a str, key: &str) -> Option<&'a str> {
    entry.split_whitespace().find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

/// Evaluates `whoami` and `clientlist -voice`. Also returns the ids of those talking.
fn status(me: &str, clients: &str) -> Option<(Status, Vec<String>)> {
    let (id, channel) = (value(me, "clid")?, value(me, "cid")?);
    let on = |entry: &str, key: &str| value(entry, key) == Some("1");
    let own = clients.split('|').find(|c| value(c, "clid") == Some(id))?;
    let (ids, talking) = clients
        .split('|')
        .filter(|c| value(c, "clid") != Some(id) && value(c, "cid") == Some(channel) && on(c, "client_flag_talking"))
        .filter_map(|c| Some((value(c, "clid")?.to_string(), unescape(value(c, "client_nickname")?))))
        .unzip();
    let alone = !clients.split('|').any(|c| value(c, "clid") != Some(id) && value(c, "cid") == Some(channel));
    let mic_muted = on(own, "client_input_muted");
    // while muted nobody hears you, even if you talk
    let i_talk = on(own, "client_flag_talking") && !mic_muted;
    Some((Status { mic_muted, sound_muted: on(own, "client_output_muted"), i_talk, talking, alone }, ids))
}

pub struct Client {
    reader: BufReader<TcpStream>,
}

impl Client {
    pub fn connect(address: SocketAddr, key: &str) -> Result<Self, Link> {
        let stream = TcpStream::connect_timeout(&address, Duration::from_millis(500)).map_err(|_| Link::NotRunning)?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut client = Client { reader: BufReader::new(stream) };
        // the key must not contain any further commands
        let key: String = key.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        match client.command(&format!("auth apikey={key}")) {
            Ok(Ok(_)) => Ok(client),
            Ok(Err(_)) => Err(Link::WrongKey),
            Err(_) => Err(Link::NotRunning),
        }
    }

    /// Outer result: connection, inner: answer or error number
    fn command(&mut self, text: &str) -> std::io::Result<Result<String, u32>> {
        self.reader.get_mut().write_all(format!("{text}\n").as_bytes())?;
        let mut data = String::new();
        loop {
            let mut line = Vec::new();
            if self.reader.read_until(b'\n', &mut line)? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("error ") {
                let id = value(rest, "id").and_then(|v| v.parse().ok()).unwrap_or(1);
                return Ok(if id == 0 { Ok(data) } else { Err(id) });
            }
            if line.contains('=') && !line.starts_with("selected ") {
                data = line.to_string();
            }
        }
    }

    pub fn read(&mut self) -> std::io::Result<Link> {
        // the tab the user currently has open
        if let Ok(tab) = self.command("currentschandlerid")?
            && let Some(id) = value(&tab, "schandlerid")
        {
            let _ = self.command(&format!("use {id}"))?;
        }
        let Ok(me) = self.command("whoami")? else { return Ok(Link::NoServer) };
        let Ok(clients) = self.command("clientlist -voice")? else { return Ok(Link::NoServer) };
        let Some((mut status, ids)) = status(&me, &clients) else { return Ok(Link::NoServer) };
        // whoever you muted yourself, you do not hear
        for (i, id) in ids.iter().enumerate().rev() {
            let answer = self.command(&format!("clientvariable clid={id} client_is_muted"))?;
            if answer.is_ok_and(|a| value(&a, "client_is_muted") == Some("1")) {
                status.talking.remove(i);
            }
        }
        Ok(Link::Online(status))
    }
}

/// The key TeamSpeak 3 has made for programs on this computer. Only read when the user asks for it.
pub fn find_key() -> Option<String> {
    #[cfg(windows)]
    let folder = std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("TS3Client");
    #[cfg(not(windows))]
    let folder = std::path::PathBuf::from(std::env::var_os("HOME")?).join(".ts3client");
    key_in(&String::from_utf8_lossy(&std::fs::read(folder.join("clientquery.ini")).ok()?))
}

fn key_in(file: &str) -> Option<String> {
    file.lines().filter_map(|l| l.split_once('=')).find(|(name, _)| name.trim() == "api_key").map(|(_, key)| key.trim().to_string()).filter(|k| !k.is_empty())
}

pub fn address() -> SocketAddr {
    ([127, 0, 0, 1], 25639).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r"clid=4 cid=1 client_nickname=Me client_flag_talking=1 client_input_muted=1 client_output_muted=0|clid=5 cid=1 client_nickname=Anna\sB\p client_flag_talking=1 client_input_muted=0|clid=6 cid=2 client_nickname=Stranger client_flag_talking=1|clid=7 cid=1 client_nickname=Quiet client_flag_talking=0";

    #[test]
    fn evaluates_the_answer() {
        let (s, ids) = status("clid=4 cid=1", CLIENTS).unwrap();
        assert_eq!(ids, ["5"]);
        assert_eq!(s, Status { mic_muted: true, sound_muted: false, i_talk: false, talking: vec!["Anna B|".into()], alone: false });
        // alone in the channel, even if there are others on the server
        assert!(status("clid=6 cid=2", CLIENTS).unwrap().0.alone);
        assert_eq!(status("clid=9 cid=1", CLIENTS), None);
        assert_eq!(status("", ""), None);
    }

    /// Small replica of the TeamSpeak server
    fn fake(key: &'static str, online: bool, anna_muted: bool) -> SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"TS3 Client\n\rWelcome to \"help\".\n\rselected schandlerid=1\n\r").unwrap();
            for line in BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok) {
                let answer = match line.as_str() {
                    l if l.starts_with("auth") => if l == format!("auth apikey={key}") { "" } else { "error id=1538 msg=invalid\\sparameter\n\r" }.to_string(),
                    "currentschandlerid" => "schandlerid=2\n\r".into(),
                    "use 2" => "selected schandlerid=2\n\r".into(),
                    "whoami" if online => "clid=4 cid=1\n\r".into(),
                    "whoami" => "error id=1794 msg=not\\sconnected\n\r".into(),
                    "clientvariable clid=5 client_is_muted" => format!("clid=5 client_is_muted={}\n\r", anna_muted as u8),
                    "clientlist -voice" => format!("{CLIENTS}\n\r"),
                    _ => "error id=256 msg=command\\snot\\sfound\n\r".into(),
                };
                let end = if answer.starts_with("error") { "" } else { "error id=0 msg=ok\n\r" };
                stream.write_all(format!("{answer}{end}").as_bytes()).unwrap();
            }
        });
        address
    }

    #[test]
    fn finds_the_key_of_teamspeak() {
        assert_eq!(key_in("[General]\r\nopen_remote=false\r\napi_key=AB-1\r\n").as_deref(), Some("AB-1"));
        assert_eq!(key_in("[General]\napi_key=\n"), None);
        assert_eq!(key_in("other_api_key=AB-1"), None);
    }

    #[test]
    fn speaks_the_protocol() {
        assert!(matches!(Client::connect(fake("AB-1", true, false), "AB-1\n").unwrap().read().unwrap(), Link::Online(s) if s.mic_muted && s.talking.len() == 1));
        // muted by me: then nobody is talking as far as I am concerned
        assert!(matches!(Client::connect(fake("AB-1", true, true), "AB-1").unwrap().read().unwrap(), Link::Online(s) if s.talking.is_empty()));
        assert_eq!(Client::connect(fake("AB-1", false, false), "AB-1").unwrap().read().unwrap(), Link::NoServer);
        assert!(matches!(Client::connect(fake("AB-1", true, false), "wrong"), Err(Link::WrongKey)));
        assert!(matches!(Client::connect(([127, 0, 0, 1], 1).into(), "x"), Err(Link::NotRunning)));
    }
}
