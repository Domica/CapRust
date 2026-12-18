# Privacy

_Last updated: 18 December 2026_

CapRust is a local desktop video editor. Editing, captions, AI inference and
export run on your machine. There is no account, no user database and no
analytics or telemetry service in the application.

Your projects (`.caprust` files), imported media, rendered output and settings
are stored on the device where you run CapRust. CapRust does not upload your
projects or media by default.

## Network access

A few features contact third-party services. These are either actions you
start yourself or a release check:

- **Update check.** Queries
  `https://api.github.com/repos/Domica/CapRust/releases` for new versions. If
  you accept an update, the installer is downloaded from GitHub Releases.
- **Optional downloads.** In **Settings → AI Models** you can download Whisper,
  Piper and ONNX models from Hugging Face and GitHub. FFmpeg is downloaded from
  the BtbN/FFmpeg-Builds GitHub release when it is not already on your `PATH`.
  Built-in sound effects are fetched from `assets.mixkit.co` only when you
  press their download button. Optional GPU plugins come from this project's
  GitHub Releases.
- **Caption translation (optional).** Choosing *Translate captions* on a
  captions clip sends that clip's caption text to the public MyMemory endpoint
  `https://api.mymemory.translated.net/get`. If you enter an email address in
  the translation settings, it is sent with those requests as MyMemory's
  contact parameter to raise the anonymous quota. Nothing is translated until
  you start the action.
- **Remote control (optional).** The MCP server binds to `127.0.0.1` by
  default. Opening it to the local network requires a pairing code; the
  resulting token is stored in local settings. The transport is not encrypted,
  so only use it on a network you trust.

No API keys are bundled in the source or needed to run CapRust. The endpoints
above belong to third parties and have their own privacy policies (GitHub,
Hugging Face, Mixkit, MyMemory); review them before using those features.

## Questions

Open an issue at <https://github.com/Domica/CapRust/issues>.
