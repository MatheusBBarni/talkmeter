# Decisions

Technical decisions, newest section last.
Each one has a date, a reason and the source we read.
"Read" means we checked the documentation or the source of that exact version.
"Measured" means we ran it.

## 2026-12-31: what ElevenLabs says about the cost of speech-to-text

Status: postponed.
We are building version 1 without an API key, so no request has been sent to ElevenLabs.
Everything in this section comes from its documentation.

| Question | What the documentation says |
| --- | --- |
| Does speech-to-text return `character-cost`? | It does not say. The [API introduction](https://elevenlabs.io/docs/api-reference/introduction) shows the header only for text-to-speech. In the [OpenAPI file](https://api.elevenlabs.io/openapi.json) the only operation that declares it is `POST /v1/sound-generation`, so a missing declaration proves nothing. |
| How do we identify a request? | The same introduction reads `request-id` and `x-trace-id` from the headers of a text-to-speech response. The [speech-to-text response](https://elevenlabs.io/docs/api-reference/speech-to-text/convert) also has an optional `transcription_id` in the body. |
| Is `scribe_v3` a valid model? | Yes, for recorded audio, on the same endpoint. See [Scribe v3](https://elevenlabs.io/docs/overview/models#scribe-v3). |
| What does `file_format=pcm_s16le_16` expect? | 16-bit little-endian PCM, 16 kHz, mono. The page promises lower latency than an encoded file. Audio must be at least 100 ms long. |
| Are `tag_audio_events` and `no_verbatim` supported? | Yes, both are optional booleans. `no_verbatim` lists `scribe_v3` as supported. |
| How do we read the balance? | [`GET /v1/user/subscription`](https://elevenlabs.io/docs/api-reference/user/subscription/get) returns `character_count`, `character_limit` and an optional `next_character_count_reset_unix`. It does not say how soon the count changes after a request. |
| What is the price? | US$ 0.20 per hour of audio on self-serve and Business plans, from the [changelog of November 17, 2026](https://elevenlabs.io/docs/changelog). A request priced below one credit costs one credit, from the October 26, 2026 entry of the same changelog. The number of credits per hour is not in the pages we read. |

There is one more possible source.
[`POST /v1/workspace/analytics/requests`](https://elevenlabs.io/docs/api-reference/analytics/workspace/requests) lists API requests, and `credits` is one of its column units.
The page does not name the columns, the delay or the key permission it needs, so version 1 does not use it.

What we do about it: the app looks at each response and picks the first source that works.

1. The `character-cost` header, shown as exact.
2. The change in `character_count` before and after the phrase, shown with `~`.
3. Audio length times the model rate, shown with `~`.
4. If none works, the app says "Cost unavailable".

Not proven yet:

- That speech-to-text returns `character-cost` or `request-id`.
- That any of the three values matches the request log in the ElevenLabs dashboard.
- How long `character_count` takes to change after a request.
- That the real service accepts our request and answers the way our local fake server does.
- That `no_verbatim` removes hesitations in Portuguese and leaves alone real words that sound like them, such as "um" and "é".

## 2026-12-31: GPUI

Status: read.

- `gpui` 0.3.0 needs `gpui_platform` 0.3.0 for the native backend. Both are pinned with `=`.
- We turn on the `runtime_shaders` feature of [`gpui_platform`](https://docs.rs/crate/gpui_platform/0.3.0/features), which compiles the Metal shaders when the app starts. `cargo build` finishes on a Mac where `xcrun metal` fails because the Metal Toolchain is missing. (Measured.) Whether the shaders compile when a window opens is still to be checked.
- `gpui-macros` 0.3.0 does not compile with Rust 1.95 because it calls `str::trim_prefix`, which became stable in [Rust 1.100.0](https://github.com/rust-lang/rust/blob/master/RELEASES.md). `rust-toolchain.toml` pins 1.100.0, the version in [GPUI's own repository](https://github.com/zed-industries/gpui/blob/main/rust-toolchain.toml). (Measured.)
- On macOS, `WindowKind::PopUp` creates an `NSPanel` with the `NonactivatingPanel` style, at pop-up level and on every Space. With `focus: false` it is ordered to the front without becoming the key window. This is in `window.rs` of [`gpui_platform_macos`](https://docs.rs/crate/gpui_platform_macos/0.3.0/source/src/window.rs).
- The same file lets every GPUI window become the key window. A click on the floating window could therefore take the keyboard, so E1 has to test clicks too.

## 2026-12-31: global shortcut with `handy-keys`

Status: read.

- We use `KeyboardListener` and not `HotkeyManager`. The state machine needs every key: the release of either modifier, `Esc`, and any other key pressed with `Command + Option`. See the [0.3.6 source](https://docs.rs/crate/handy-keys/0.3.6/source/src/listener.rs).
- The listener needs the Accessibility permission even when it blocks nothing.
- It also reports the events our own process posts, so the simulated `Cmd+V` must not reach the state machine as a user key.

## 2026-12-31: clipboard with `NSPasteboard`, not `arboard`

Status: read.

- [`arboard` 3.7.0](https://docs.rs/arboard/3.7.0/arboard/) reads text, HTML, images and file lists, one kind at a time.
- A clipboard item can hold several types at once, including private types of the app that wrote it. Saving and restoring through `arboard` would lose them.
- On macOS we use `NSPasteboard` through `objc2-app-kit` and keep every item with every type. `arboard` can come back for Windows and Linux.

## 2026-12-31: simulated `Cmd+V` with `CGEvent`, not `enigo`

Status: read.

- [`enigo` 0.6.1](https://docs.rs/crate/enigo/0.6.1/source/src/macos/macos_impl.rs) holds a modifier by pressing its key, which posts a modifier change event.
- `handy-keys` 0.3.6 tracks each modifier by flipping its stored state on every such event, and does not check whether our own process posted it. See `FlagsChanged` in its [macOS listener](https://docs.rs/crate/handy-keys/0.3.6/source/src/platform/macos/listener.rs).
- If the user still holds `Command` when the text is pasted, the stored state would flip and the next shortcut could fail.
- We post only the `V` key, with the `Command` flag on the event itself. `enigo` can come back for Windows and Linux.

## 2026-12-31: timing of the double tap

- A tap is a press released in under 300 ms.
- The second press counts as a double tap when it comes up to 300 ms after the first one is released.
- Measuring from the first press would leave too little time for a two-key shortcut.

## 2026-12-31: `Esc` while recording hands-free

- `Esc` cancels a hands-free recording and does not reach the app in front, where it could close a dialog or stop a running task.
- It is held back only during a hands-free recording. At any other moment `Esc` goes through.
- `Command + Option` with another key, such as `Command + Option + Esc`, always goes through.

## 2026-12-31: signing local builds

Status: measured with Talkmeter itself.

- macOS recognizes an app by its designated requirement when it checks permissions such as Accessibility. See Apple's [TN3127](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements).
- With an ad hoc signature the requirement changed on every build. With a certificate it stayed the same for two builds with different code.
- `scripts/bundle.sh` signs ad hoc by default, so nobody needs a certificate to build. It uses one only if its hash is in `TALKMETER_SIGN_IDENTITY` or in `signing.local`, which Git ignores.
- The bundle identifier is `io.github.matheusbbarni.talkmeter`. Changing it would drop the permissions already granted.
- Whether the permission really survives a rebuild is still to be checked on screen.

## 2026-12-31: keeping the floating window away from the keyboard

Status: tested in code, not yet on screen.

- GPUI 0.3.0 has no option to stop a click from giving the keyboard to a pop-up. We replace the answer of `canBecomeKeyWindow` and `canBecomeMainWindow` in its `GPUIPanel` class, only for panels that do not activate the app.
- The change is on the class and not on one window, because AppKit can swap the class of an instance to observe it. See `build_window_class` in the [GPUI window source](https://docs.rs/crate/gpui_platform_macos/0.3.0/source/src/window.rs).
- The window is created hidden. If it could still take the keyboard, it stays hidden and the app logs an error.
- As a result, "Try again" and "Erase audio" only work with the mouse.
- The app has no Dock icon from the start, with `with_windowing(WindowingRequest::Headless)`. See `set_initial_windowing` in the [GPUI platform source](https://docs.rs/crate/gpui_platform_macos/0.3.0/source/src/platform.rs).
- A failed phrase has a second button, "Erase audio", which is not in the original plan. Without it, the failure would stay on screen until a retry works or a new recording starts, because the audio is kept until the user decides.
- The label says what is lost, because there is no way back. When the clipboard refused the text, the audio is already gone, so the button says "Erase text".
- We found no way in GPUI 0.3.0 to make VoiceOver announce a change of state by itself. The labels are there.

## 2026-12-31: finding the `V` key

Status: tested in code with the layouts that come with macOS, not yet with Dvorak in use.

- `V` is not on the same key in every layout: key 47 in Dvorak and key 9 in US, ABC, Brazilian ABNT2, French and Russian.
- We look it up in the current layout with `UCKeyTranslate`, on the main thread. If that thread does not answer in 200 ms, we use the US position.

## 2026-12-31: which fields get a paste

Status: tested in code, not yet on screen.

- While any app has secure input on, as password fields do, the app only copies.
- Text that says it is read-only counts as uncertain, because we expect a terminal to report itself that way. The app pastes, leaves the text in the clipboard and says so.
- Electron apps are asked for their accessibility tree with [`AXManualAccessibility`](https://www.electronjs.org/docs/latest/tutorial/accessibility) when the recording starts, so it can be ready when the text arrives.

## 2026-12-31: borrowing the clipboard

Status: tested with private pasteboards, never with the real clipboard.

- The previous content comes back 500 ms after the paste, unless something else was copied in between.
- Our text is marked with `org.nspasteboard.TransientType` from [nspasteboard.org](http://nspasteboard.org), which asks clipboard managers not to record it.
- Since macOS 15.4, reading the general clipboard from code [can make the system ask the user](https://developer.apple.com/documentation/appkit/nspasteboard/accessbehavior-swift.enum). Saving the previous content is such a read. If the user denies it, the app pastes and leaves the text in the clipboard.
- If the clipboard refuses the text, the app keeps it and "Try again" only delivers it again. Nothing is sent twice.

## 2026-12-31: other details of the shortcut

- A mouse click with the shortcut held cancels the recording, like any other key.
- A second press held for 300 ms or more becomes a hold.
- In hands-free mode the recording ends when the new tap is released, not when it is pressed. That leaves time to see that `Command + Option + Esc` is for another app.
- A lone tap after a failure does not lose the audio or the text that was kept.

## 2026-12-31: hesitations stay out of the text

Status: read, not tried with the real service.

- `no_verbatim` is on by default, so sounds such as "hmmm" should not reach the text. The [speech-to-text reference](https://elevenlabs.io/docs/api-reference/speech-to-text/convert) says it removes filler words, false starts and non-speech sounds, and lists `scribe_v3` as supported.
- The client accepts it on or off. The switch in the settings is still to come, so for now it is always on.
- We do not filter words ourselves. "Um" is a hesitation in English and a word in Portuguese, so a list would damage correct text.
- When nothing is left after the hesitations, the app pastes nothing, leaves the clipboard alone and still shows the cost, because the request was charged.

## 2026-12-31: where the API key lives and how it is tested

Status: tested with a local fake server and a fake keychain. The real Keychain and the real service have not been tried.

- The key is saved only in the login keychain, with [`keyring`](https://docs.rs/keyring/4.2.0/keyring/) 4.2.0, under the bundle identifier. The settings window gets back the last four characters and nothing else.
- "Test key" reads the balance with [`GET /v1/user/subscription`](https://elevenlabs.io/docs/api-reference/user/subscription/get). It sends no audio, so it should cost nothing. It does not prove that the key can transcribe, and the window does not claim that.
- The link to create a key is the one in the [quickstart](https://elevenlabs.io/docs/eleven-api/quickstart). The page behind it needs an account, so it has not been opened.
- A key that works but cannot read the balance gets its own message, because it is not an invalid key.
- A missing permission can arrive in two ways, and both count. The [errors page](https://elevenlabs.io/docs/eleven-api/resources/errors) lists 403 with the code `insufficient_permissions`. A [response posted in a forum](https://bbs.pyvideotrans.com/show/2624), dated January 2026, shows 401 with `missing_permissions` in `detail.status` and no code. That second one is only a report from a user, not tried with the real service. Reading that 401 as an invalid key would send the user to replace a key that works.
- Requests go through [`reqwest`](https://docs.rs/reqwest/0.13.6/reqwest/struct.ClientBuilder.html) with retries and redirects turned off. A retry could be charged twice, and a redirect would take the `xi-api-key` header to another address.
- Our errors never repeat what the server, the HTTP client or the keychain said, because any of them could contain the key. A test collects the logs of the whole process and looks for it. That test speaks plain HTTP to the fake server, so the logs of a real TLS connection were only read in the code of the libraries, not tested.
- While the app still pastes a fixed sentence, it does not ask for a key, and a missing key does not open the settings window. Both turn on together with the microphone. Until then only the "Open settings" button of the "Talkmeter is ready" notice opens that window.
- Still to be checked: whether macOS asks for access to the saved key again after each build.

## 2026-12-31: one copy of the app at a time

Status: tested in code, not yet on screen.

- Two copies would both hear the shortcut, so one phrase could be pasted and charged twice.
- When the same bundle is opened again, macOS should tell the running app instead of starting another one. GPUI passes that on through [`on_reopen`](https://docs.rs/gpui/0.3.0/gpui/struct.Application.html#method.on_reopen), but only while no window of ours is visible. See `should_handle_reopen` in the [GPUI platform source](https://docs.rs/crate/gpui_platform_macos/0.3.0/source/src/platform.rs).
- That does not cover a second bundle, `open -n` or the binary started from a terminal. For those, the first copy takes a lock, and the next one leaves before it listens to the shortcut.
- The app keeps two files in `~/Library/Application Support/Talkmeter`, and neither has any data. `running.lock` is the file we lock. `running.sock` is a socket where the second copy tells the first one to show its window.
- The lock is [`File::try_lock`](https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock) from the standard library. The system releases it when the process ends, even after a crash, so both files can stay behind without harm.
- If the folder or the lock fails, the app opens anyway and logs an error. We prefer the risk of a second copy to an app that does not open.
- Still to be checked on screen: opening the app again from Finder while it has no Dock icon.

## 2026-12-31: waiting for the Accessibility permission

Status: tested with a simulated permission. Nobody has granted or taken away the real one with this code yet.

- Without the permission the app stays open, asks macOS for it once and says in the floating window that it is waiting. The shortcut should start to work within about a second of the permission, with no restart.
- If the permission is taken away while the app is open, the app stops listening to the keyboard and shows the notice again. It does not ask macOS a second time. A second later it checks what macOS answers now.
- A recording in progress is discarded, because the release of the shortcut would never arrive. A transcription, a delivery, or the audio or text kept by a failure is not touched.
- macOS posts `com.apple.tcc.access.changed` when permissions change. We found that name in [`handy-keys`](https://docs.rs/crate/handy-keys/0.3.6/source/src/platform/macos/listener.rs) and not in the documentation of Apple. We read it with `notify_check`, from `man 3 notify`, after each key or once a second.
- After a change we create an empty event tap to learn whether the permission is there, because `AXIsProcessTrusted` can keep an old answer. We do not do this in a loop: `handy-keys` used to ask about its tap ten times a second, and that [crashed a whole Mac](https://github.com/cjpais/Handy/issues/1827). It was fixed in 0.3.3, and we use 0.3.6.
- When the answer of macOS goes from "no" to "yes", it may still refuse the event tap for a moment. The app tries again every second, up to five times, with the notice about the permission still on screen. Only then does it say that the shortcut failed, write the reason to the log and go back to trying every 30 seconds. This is the same for a first permission and for one that was taken away and came back. The delay was simulated in the tests, not seen on a real Mac.
- There is one exception. After the permission is taken away, macOS may go on answering "yes" without ever having said "no". A refused event tap then proves nothing, because the permission is probably still missing. The app keeps the notice about the permission, says nothing about a failure and tries again every 30 seconds. If the permission did come back and macOS refuses the first tries, the notice stays until the next of those tries.
- An announced change can be about any app, so it does not renew those five tries. It only brings the next try forward, and that has a limit too: five times, and each one spent takes 30 seconds to come back. With a change every second for ten minutes, the tests allow at most 50 event taps. Without the limit there were 599.
- While the shortcut works, each announced change creates up to four empty event taps, with no limit over time: two are ours, and two come from `handy-keys`, which checks on its own and stops listening when the permission is gone. It does not tell the app, so our check is what shows the notice and discards the recording. We accept that cost, because permissions rarely change. The two of `handy-keys` were read in its code, not measured.
- If the shortcut fails for another reason, the window says so, the reason goes to the log, and the app tries again every 30 seconds.
- The log says when the shortcut starts, when the permission is missing and how each delivery ended. Presses of the shortcut are logged only at `debug`. Those lines have fixed text, so they cannot carry another key or what was dictated. The only variable part is the reason of a shortcut that failed to start, which comes from `handy-keys`.

## 2026-12-31: a failure caused by the API key

Status: tested against a fake provider.

- When the provider rejects the key, or the key may not transcribe, "Try again" would only fail again. The window offers "Open settings" instead. The audio stays in memory.
- "Try again" comes back when a new key is saved or when the saved key passes the test in the settings. A key that passes but cannot read the balance counts too. Testing a key that was typed and not saved does not.
- Nothing is sent again by itself.
- If the key changed while an answer was on its way, that answer does not blame the new key.
- Of these failures, only a rejected key opens the settings by itself, once per request. If the key was removed while the audio was being transcribed, the settings ask for a key instead of saying that it was rejected.
