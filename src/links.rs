//! What voice chats tell about themselves: who is talking and who is muted. TeamSpeak 3 and
//! Discord do so once the user has connected them; all others are only known by their sound.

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
    /// not connected by the user
    #[default]
    Off,
    NotRunning,
    /// the voice chat refuses the access
    Refused,
    /// the program is running, but the user is in no channel
    NoChannel,
    Online(Status),
}

impl Link {
    pub fn status(&self) -> Option<&Status> {
        if let Link::Online(status) = self { Some(status) } else { None }
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Links {
    pub teamspeak: Link,
    pub discord: Link,
}

impl Links {
    /// Those that know exactly what is going on, by the name of the program
    pub fn online(&self) -> impl Iterator<Item = (&'static str, &Status)> {
        [("teamspeak", &self.teamspeak), ("discord", &self.discord)].into_iter().filter_map(|(app, link)| Some((app, link.status()?)))
    }

    pub fn of(&self, app: &str) -> Option<&Status> {
        self.online().find(|(name, _)| *name == app).map(|(_, status)| status)
    }

    /// Does this program report about itself, also outside of a channel?
    pub fn connected(&self, app: &str) -> bool {
        [("teamspeak", &self.teamspeak), ("discord", &self.discord)].iter().any(|(name, link)| *name == app && matches!(link, Link::NoChannel | Link::Online(_)))
    }

    /// Names of the others who can be heard right now
    pub fn talking(&self) -> Vec<String> {
        self.online().filter(|(_, s)| !s.sound_muted).flat_map(|(_, s)| s.talking.clone()).collect()
    }
}
