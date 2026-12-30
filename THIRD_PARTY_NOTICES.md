# Third-party notices

This app bundles the following third-party works. They remain under their own licenses.

## Lomasub-open model

- **Work:** Lomasub-open, a Thai speech-to-text model by Nawawit Kessaraphong / Loma Sub.
- **Project page:** <https://lomasub.ai/open>
- **Model repository:** <https://huggingface.co/lomasub/lomasub-open>
- **Revision used:** `a72b343410d960b3cc9698b517345ccd0eefc13c`
- **Bundled file:** `ggml-lomasub-open-q4_0.bin` (4-bit quantization, 102,627,514 bytes), redistributed unchanged.
- **SHA-256:** `1f49ca324ccb0cd37fbcee1d3a14f84e77c66bcea3199165d8bf8d8e8a95a4dc`
- **License:** Apache License 2.0. The full text is in [`licenses/Lomasub-open-LICENSE`](licenses/Lomasub-open-LICENSE).

## whisper.cpp and whisper-rs

- **whisper.cpp** by The ggml authors, MIT License. Bundled and compiled through the `whisper-rs-sys` crate (<https://crates.io/crates/whisper-rs-sys>).
- **whisper-rs** by tazz4843, Unlicense (<https://crates.io/crates/whisper-rs>).

## Noto Sans Thai

- **Font:** Noto Sans Thai, Regular / Medium / SemiBold / Bold, Copyright 2022 The Noto Project Authors.
- **Source:** <https://github.com/notofonts/noto-fonts>
- **License:** SIL Open Font License, Version 1.1. The full text is in [`assets/fonts/OFL.txt`](assets/fonts/OFL.txt).

## App artwork

The app icon, menu-bar icon and window mark are derived from the speech-bubble PNG supplied for this project (kept as [`assets/talking-bubbles.png`](assets/talking-bubbles.png)). The source artwork is not a third-party work bundled by the template; the derived PNG/ICNS files live in [`assets/`](assets).

## Rust crates

The app is built with open-source Rust crates including eframe/egui, cpal, rubato, hound, tray-icon, muda, arboard, core-graphics, core-foundation, objc2, macos-accessibility-client, and their transitive dependencies. Exact versions are pinned in [`Cargo.lock`](Cargo.lock); their licenses are available from <https://crates.io>.
