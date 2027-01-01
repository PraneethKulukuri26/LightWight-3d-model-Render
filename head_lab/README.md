# Head Lab

A small 3D playground for GNM heads and any other `.glb` file. Written in Rust.

Start HeadLab, or drop a `.glb` on its window. To move faces it needs
`models/v4_0/gnm_head.npz`, which it looks for next to itself and in the folders above it.
Any other `.glb` can be viewed, sculpted, painted and wobbled.

## Speech

Choose a head, type a text and press **Speak**. Or press **Use a recording...** (or drop a sound
file on the window): wav, mp3, m4a, flac and the sound of an mp4 work everywhere, wma on Windows.
WhatsApp voice notes (opus) need `ffmpeg` on the computer.

- Typed text uses the computer's voices. Windows also tells the exact time of every sound
  (`src/voice/windows.rs`); on Mac and Linux (`src/voice/portable.rs`) he is listened to, like a recording.
- A recording is listened to by a small network (`src/listen.rs`, `assets/listen.bin`). It was
  taught with Windows' English voices: see `teach_listen.py` in the folder above.
- `src/mouth.rs` describes each of the 17 mouth shapes in millimetres; change them there.
- Nothing is sent anywhere.

## Mouse and keys

| Mouse | |
|---|---|
| Left-drag | Turn the view, or use the chosen tool |
| Right-drag / Shift-drag / Wheel | Turn / move / zoom |
| 1 to 8, Ctrl+Z | Choose a tool, undo |

Build it again after changing the code:

    cargo test
    cargo build --release

`--script` plays back mouse steps for testing; see `src/script.rs`.

To teach the recording listener again, put many sentences in a text file (the 20 in
`tests/lines.txt` are only a start; about 170 were used) and follow the steps in `teach_listen.py`.

`assets/expressions.npz` holds the average of GNM's 20 named expressions (Apache 2.0).
