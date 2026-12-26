//! Status aus TeamSpeak 3 ueber die mitgelieferte ClientQuery-Schnittstelle (nur lesend).
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Status {
    pub mic_muted: bool,
    pub sound_muted: bool,
    /// man selbst wird gerade uebertragen
    pub i_talk: bool,
    /// Namen der anderen, die gerade sprechen
    pub talking: Vec<String>,
    /// niemand sonst ist im Channel
    pub alone: bool,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub enum Link {
    /// kein Schluessel hinterlegt
    #[default]
    NoKey,
    NotRunning,
    WrongKey,
    /// TeamSpeak laeuft, ist aber mit keinem Server verbunden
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
            ('\\', _) => {} // Steuerzeichen
            _ => result.push(c),
        }
    }
    result
}

fn value<'a>(entry: &'a str, key: &str) -> Option<&'a str> {
    entry.split_whitespace().find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

/// Wertet `whoami` und `clientlist -voice` aus. Dazu die Nummern der Sprechenden.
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
    // stumm geschaltet hoert einen niemand, auch wenn man redet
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
        // der Schluessel darf keine weiteren Befehle enthalten
        let key: String = key.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        match client.command(&format!("auth apikey={key}")) {
            Ok(Ok(_)) => Ok(client),
            Ok(Err(_)) => Err(Link::WrongKey),
            Err(_) => Err(Link::NotRunning),
        }
    }

    /// Aeusseres Ergebnis: Verbindung, inneres: Antwort oder Fehlernummer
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
        // der Tab, den der Nutzer gerade offen hat
        if let Ok(tab) = self.command("currentschandlerid")?
            && let Some(id) = value(&tab, "schandlerid")
        {
            let _ = self.command(&format!("use {id}"))?;
        }
        let Ok(me) = self.command("whoami")? else { return Ok(Link::NoServer) };
        let Ok(clients) = self.command("clientlist -voice")? else { return Ok(Link::NoServer) };
        let Some((mut status, ids)) = status(&me, &clients) else { return Ok(Link::NoServer) };
        // wen man selbst stumm geschaltet hat, den hoert man nicht
        for (i, id) in ids.iter().enumerate().rev() {
            let answer = self.command(&format!("clientvariable clid={id} client_is_muted"))?;
            if answer.is_ok_and(|a| value(&a, "client_is_muted") == Some("1")) {
                status.talking.remove(i);
            }
        }
        Ok(Link::Online(status))
    }
}

pub fn address() -> SocketAddr {
    ([127, 0, 0, 1], 25639).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r"clid=4 cid=1 client_nickname=Ich client_flag_talking=1 client_input_muted=1 client_output_muted=0|clid=5 cid=1 client_nickname=Anna\sB\p client_flag_talking=1 client_input_muted=0|clid=6 cid=2 client_nickname=Fremd client_flag_talking=1|clid=7 cid=1 client_nickname=Still client_flag_talking=0";

    #[test]
    fn wertet_die_antwort_aus() {
        let (s, ids) = status("clid=4 cid=1", CLIENTS).unwrap();
        assert_eq!(ids, ["5"]);
        assert_eq!(s, Status { mic_muted: true, sound_muted: false, i_talk: false, talking: vec!["Anna B|".into()], alone: false });
        // allein im Channel, auch wenn auf dem Server noch andere sind
        assert!(status("clid=6 cid=2", CLIENTS).unwrap().0.alone);
        assert_eq!(status("clid=9 cid=1", CLIENTS), None);
        assert_eq!(status("", ""), None);
    }

    /// Kleiner Nachbau des TeamSpeak-Servers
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
    fn spricht_das_protokoll() {
        assert!(matches!(Client::connect(fake("AB-1", true, false), "AB-1\n").unwrap().read().unwrap(), Link::Online(s) if s.mic_muted && s.talking.len() == 1));
        // von mir stumm geschaltet: Fuer mich spricht dann niemand
        assert!(matches!(Client::connect(fake("AB-1", true, true), "AB-1").unwrap().read().unwrap(), Link::Online(s) if s.talking.is_empty()));
        assert_eq!(Client::connect(fake("AB-1", false, false), "AB-1").unwrap().read().unwrap(), Link::NoServer);
        assert!(matches!(Client::connect(fake("AB-1", true, false), "falsch"), Err(Link::WrongKey)));
        assert!(matches!(Client::connect(([127, 0, 0, 1], 1).into(), "x"), Err(Link::NotRunning)));
    }
}
