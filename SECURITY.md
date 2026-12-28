# Security

Please report a security problem privately through **Security > Report a vulnerability** on GitHub, not in a public issue. Say how to reproduce it and which version you use. Only the newest version gets fixes; the app updates itself.

What matters most here:

- The updater only accepts packages from this repository's releases and checks their SHA-256 sum. The programs are not signed yet.
- The port for game reports listens on this computer only and needs a token.
- The TeamSpeak key and the token are stored in the settings file on your computer. `ogb` never prints them.
- The access to Discord is only kept in memory and never saved.
- Notifications are only read after you pick a messenger for the overlay, and only while you play. The app then sees that other programs sent one, but keeps only the messages of the programs you picked, in memory and for a few seconds. They are never saved, printed by `ogb` or sent.
- The microphone is processed on your computer. Nothing is recorded or sent.
