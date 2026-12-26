# Shade for desktop

A private chat app on Nostr, for the Mac. Written in Rust with [Freya](https://freya.dev). It talks to Shade for Android and to other Nostr apps that support NIP-17. Website: https://joinshade.app

## Build

Needs a recent Rust (made with 1.100) and Xcode's command line tools.

    ./bundle.sh                                           make Shade.app next to this folder
    cargo run --release                                   run without the bundle (no notifications)
    cargo run --release -- --demo                         made-up people, no connection
    cargo run --features look --bin look -- rest out.png  draw one screen to a file

Each build has a new signature, so after an update the Mac may ask for your password before Shade can read its key.

Your data is in `~/Library/Application Support/Shade`, encrypted with a key in the Keychain ("Shade").

`talk` and `drive` are for tests. They only use a relay on this computer (ports 7777 and 7778).

## Source

- `engine/` accounts, messages, storage and photos, without any window
- `model.rs` what the window knows, and everything a click can do
- `window.rs` `room.rs` `panel.rs` `pop.rs` `settings.rs` `welcome.rs` the screens
- `shade.rs` the shade, `design.rs` colours, text, icons and pictures
- `call.rs` the call screen, `engine/calls.rs` the call itself
- `mac.rs` notifications, sound and the password prompt
- `people.rs` the made-up people
- `vendor/` two Freya crates with small changes, listed in `vendor/README.md`

## What others can see

- Public: your name, your picture number, your public key, and the relays you use.
- New versions are announced in a signed Nostr event (kind 30078, `d` tag `shade/releases`), read from the same relays every few hours. GitHub is only contacted when you press Update.
- Relays: who a sealed message is for, roughly when, and your internet address. Not the text or the sender's key.
- Photo hosts: scrambled bytes and your internet address.
- Calls: the sound is end-to-end encrypted and always goes through our own relay, so the other person never sees your internet address. The relay sees both addresses, when you talk and for how long. It keeps no log. Call requests follow a proposed standard (NIP-AC, kinds 25050 to 25055 inside kind 21059).

Peek messages and scratch photos are manners, not guarantees. A changed app can keep anything it receives. Nobody outside the project has reviewed the security yet.

## Credits

Shade is free software under the GNU GPL, version 3 or later. See `LICENSE`. If you give someone the app, offer them this source too.

- Shade for Android, whose message handling this follows, is built on parts of Coop, Copyright (C) 2026 Ren Amamiya & other Coop contributors, GPL-3.0-or-later: https://git.reya.info/reya/coop-mobile
- Freya (MIT, `vendor/LICENSE-freya`), rust-nostr (MIT), and the other crates in `Cargo.toml`
- WebRTC (BSD) through LiveKit's libwebrtc (Apache-2.0), see `LICENSE-webrtc`
- The Onest font (OFL, `assets/fonts/OFL.txt`)
