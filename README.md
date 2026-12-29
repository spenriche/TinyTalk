<p align="center">
  <img src="docs/icon.png" alt="TinyTalk" width="96" height="96">
</p>

# TinyTalk

## Download

**[Download TinyTalk-Setup.exe](https://github.com/spenriche/TinyTalk/releases/latest/download/TinyTalk-Setup.exe)**

That link always serves the installer from the newest GitHub release.

- Per-user install. No administrator rights.
- Windows 10 or Windows 11, x64.
- The first launch downloads the English TinyASR model (about 32 MiB) and Silero VAD (about 2 MiB) into `%APPDATA%\TinyTalk\models`. The installer does not include the model.
- The installer is unsigned. If SmartScreen says Windows protected your PC, click **More info**, then **Run anyway**.

![TinyTalk settings](docs/settings.png)

Offline voice-to-text for Windows. Press a shortcut, speak, and the transcript is pasted into the focused app. Recognition uses [TinyASR](https://github.com/dkaraush/tinyasr) only. The UI is native Win32, so there is no WebView and no second speech engine.

TinyTalk covers the same dictation loop as [Handy](https://github.com/cjpais/handy): global shortcut, push-to-talk or toggle, microphone choice, a small overlay, paste or type, tray, start at login, optional sound cues, history, language selection, custom words, replacements, and model download. It skips Handy pieces that need a large model stack or a cloud LLM: Whisper/Parakeet, GPU backends, and LLM post-processing.

The settings window follows the Windows app theme and groups the options into General, Input, Output, Vocabulary, Model, and History. The tray icon switches between idle, recording, and transcribing. Settings and history stay in `%APPDATA%\TinyTalk`.

## Use

1. Run `TinyTalk-Setup.exe` (per-user, no admin) or the portable `tinytalk.exe`.
2. On first launch TinyTalk downloads the English TinyASR pack (`en-ru-uk.tzf.gz`, about 32 MiB) and Silero VAD (about 2 MiB) into `%APPDATA%\TinyTalk\models`. The installer does not bundle the model, so the installer stays small.
3. Default shortcut: **Ctrl+Space**.
   - Hold longer than 300 ms: push-to-talk.
   - Tap: recording stays on until the next press.
   - Esc cancels the current recording.
4. Left-click the tray icon for settings. Right-click for the menu.

Language **auto** downloads `tinylid.bin.gz` (about 4 MiB) and picks one language before the final pass. English is the default. Other languages need their TinyASR pack from Settings.

Paste methods:

- **Clipboard paste**: copies the transcript, sends Ctrl+V, then restores the previous clipboard.
- **Type text**: types Unicode into the focused window.
- **History only**: saves the transcript and copies it, without pasting.

## Data

Everything lives under `%APPDATA%\TinyTalk\`:

| Path | Contents |
| --- | --- |
| `settings.json` | Shortcut, microphone, language, paste, and the other options |
| `history.json` | Recent transcripts |
| `models\` | Downloaded `.gz` files and the unpacked `.tzf` / `.onnx` / `.bin` files |
| `tinytalk.log` | Startup, download, and transcription log |

The model stays loaded for 5 minutes after the last dictation, then unloads so idle RAM drops.

## Command line

```text
tinytalk.exe --hidden
tinytalk.exe --toggle
tinytalk.exe --download-models
tinytalk.exe --transcribe path\to\clip.wav
```

`--transcribe` uses the same decode, resample, silence trim, TinyASR pass, custom words, and replacements as a microphone dictation. It prints the transcript.

## Build

Needs Rust stable (MSVC) and the Visual Studio C++ build tools.

```powershell
cargo build --release -p tinytalk
cargo build --release -p tinytalk-setup
```

Outputs:

- Portable app: `target\release\tinytalk.exe`
- Per-user installer: `target\release\tinytalk-setup.exe`

The installer copies the app to `%LOCALAPPDATA%\Programs\TinyTalk`, adds a Start Menu shortcut, and registers an uninstall entry under the current user. It does not request administrator rights.

## License

TinyTalk is MIT. TinyASR and its models are Apache-2.0. Silero VAD is MIT. Model files are downloaded from [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR).
