# Head Lab

A small, light 3D playground for heads, written in Rust. Turn a head, pull its cheeks, change its
face, and **make it speak with matching lips**. For Windows, Mac and Linux; no installation, works offline.

## Get it

Download the newest version from
**[Releases](https://github.com/PraneethKulukuri26/LightWight-3d-model-Render/releases/latest)**, unpack it
and start HeadLab. The trial head opens by itself. The program is not signed, so the first time:

- **Windows:** if "Windows protected your PC" appears, press *More info*, then *Run anyway*.
- **Mac:** open it once, then go to *System Settings > Privacy & Security* and press *Open Anyway*.
- **Linux:** run `./HeadLab` in the unpacked folder. For typed speech, first `sudo apt install espeak-ng`.

Keep the files together: to move faces, the program needs `models/v4_0/gnm_head.npz`.

## What it does

- **Speech:** type a sentence, or use a recording (wav, mp3, m4a, flac and more; WhatsApp
  voice notes also need [ffmpeg](https://ffmpeg.org)). The lips, jaw and tongue follow the words.
- **Expressions:** 20 ready-made ones, or mix your own. Head and eyes can follow the mouse.
- **Face shape:** random people, or any of GNM's 636 controls.
- **Hands-on tools:** pull, puff, dent, smooth, poke and paint, with jelly movement and undo.
- Opens other `.glb` files too (viewing, sculpting and painting only), and saves `.glb` and pictures.

## Good to know

- Typed text uses the voices of your computer. On Windows the lip timing is exact.
- On Mac and Linux, and for recordings everywhere, a small network listens and finds the mouth shapes.
  It was taught with three English computer voices, so other voices and languages are less exact.
- Nothing is sent anywhere.

## Build it yourself

Install [Rust](https://rustup.rs) (on Linux also `sudo apt install libasound2-dev pkg-config`), then:

    cd head_lab
    cargo test
    cargo build --release

The program is then in `head_lab/target/release`. More in [head_lab/README.md](head_lab/README.md).

Every push to `main` is tested, built for the three systems and published under Releases with the next
version number. For a bigger step, change `version` in `head_lab/Cargo.toml`.

## Credits and licences

- Head Lab: [MIT](LICENSE).
- The head model `models/v4_0/gnm_head.npz`, and `expressions.npz` and `gnm_reference.npz` made with it,
  come from [Google's GNM](https://github.com/google/GNM), [Apache License 2.0](LICENSE-GNM).
  The model file is unchanged.
- The trial head is not a real person: it was made from AI-generated pictures.
