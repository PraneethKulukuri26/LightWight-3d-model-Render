# Head Lab

A small, light 3D playground for heads, written in Rust. Turn a head, pull its cheeks, change its
face, and **make it speak with matching lips**. One 7 MB program, no installation, works offline.

## Try it (Windows)

1. Press **Code > Download ZIP** and unpack it (or `git clone` this repository).
2. Start `HeadLab.exe`. The trial head `examples/person1/head_photo_colors.glb` opens by itself.

Windows may warn about an unknown program, because it is not signed.
Keep the folders together: to move faces, the program needs `models/v4_0/gnm_head.npz`.

## What it does

- **Speech:** type a sentence, or use a recording (wav, mp3, m4a, wma, flac; WhatsApp voice notes
  also need [ffmpeg](https://ffmpeg.org)). The lips, jaw and tongue follow the words.
- **Expressions:** 20 ready-made ones, or mix your own. Head and eyes can follow the mouse.
- **Face shape:** random people, or any of GNM's 636 controls.
- **Hands-on tools:** pull, puff, dent, smooth, poke and paint, with jelly movement and undo.
- Opens other `.glb` files too (viewing, sculpting and painting only), and saves `.glb` and pictures.

## Good to know

- Only Windows for now, because speech uses Windows' own voices.
- Typed text has exact lip timing. Recordings are understood by a small network that was taught
  with three English computer voices, so other voices and languages are less exact.
- Nothing is sent anywhere.

## Build it yourself

Install [Rust](https://rustup.rs), then:

    cd head_lab
    cargo test
    cargo build --release

The program is then `head_lab/target/release/head-lab.exe`. More in [head_lab/README.md](head_lab/README.md).

## Credits and licences

- Head Lab: [MIT](LICENSE).
- The head model `models/v4_0/gnm_head.npz`, and `expressions.npz` and `gnm_reference.npz` made with it,
  come from [Google's GNM](https://github.com/google/GNM), [Apache License 2.0](LICENSE-GNM).
  The model file is unchanged.
- The trial head is not a real person: it was made from AI-generated pictures.
