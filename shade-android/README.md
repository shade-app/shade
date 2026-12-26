# Shade for Android

A private chat app on Nostr. No phone number and no email. Pull the shade down and a chat turns into pixels.

Messages follow NIP-17, so other Nostr apps that support it can talk to Shade. Website: https://joinshade.app

## Build

Needs JDK 21 and the Android SDK (36).

    ./gradlew assembleDebug      # test build
    ./gradlew assembleRelease    # signed if ../shade-signing exists

Never share `shade-signing`. Keep a backup: updates must be signed with the same key.

## What others can see

- Public: your name, your picture number, your public key, and the relays you use.
- New versions are announced in a signed Nostr event (kind 30078, `d` tag `shade/releases`), read from the same relays every few hours. GitHub is only contacted when you press Update.
- Relays: who a sealed message is for, roughly when, and your internet address. Not the text or the sender's key.
- Photo hosts: scrambled bytes and your internet address.
- Calls: the sound is end-to-end encrypted and always goes through our own relay, so the other person never sees your internet address. The relay sees both addresses, when you talk and for how long. It keeps no log. Call requests follow a proposed standard (NIP-AC, kinds 25050 to 25055 inside kind 21059).

## Shade's own additions

Other Nostr apps ignore these tags and show an ordinary message or photo.

- `["shade","peek"]` on a kind 14 message: read once. It also carries an `expiration` of a week at most.
- `["shade","peeked"]` on a kind 5 deletion: the reader has read it, so the sender's copy goes too. One-to-one chats only, and only for peek messages.
- `["shade","scratch"]` on a kind 15 photo: covered until it is rubbed clear.

These are manners, not guarantees. A changed app can keep anything it receives. Nobody outside the project has reviewed the security yet.

## Credits

Shade is free software under the GNU GPL, version 3 or later. See `LICENSE`. If you give someone the app, offer them this source too.

- Coop, Copyright (C) 2026 Ren Amamiya & other Coop contributors, GPL-3.0-or-later: https://git.reya.info/reya/coop-mobile. `SignerApp.kt` and parts of `Alerts.kt` come from Coop and were changed for Shade in 2026.
- rust-nostr (MIT), packaged as nostr-sdk-kmp
- WebRTC (BSD, `app/src/main/assets/www/lib/LICENSE-webrtc`), packaged by webrtc-sdk
- React (MIT, `app/src/main/assets/www/lib/LICENSE-react`), ZXing (Apache-2.0), AndroidX and Kotlin coroutines (Apache-2.0)
- Fonts: see `app/src/main/assets/www/fonts/OFL.txt`
