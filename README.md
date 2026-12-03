# RacingMusicViz

RacingMusicViz is a Rust desktop music visualizer. Play a local audio file and switch between scenes that react to the track. The app supports MP3, WAV, FLAC, and Ogg Vorbis.

## Run on Windows

Build from the repository root with the stable Rust toolchain and a working Windows audio output device.

```powershell
cargo run --locked --release
```

Press **O** to choose a track. The app decodes and analyzes the file before playback, which can take longer for large files.

| Key | Action |
| --- | --- |
| **1**, **2**, **3** | Switch scenes |
| **Space** | Pause or resume |
| **Left**, **Right** | Seek five seconds |
| **R**, **L** | Restart or toggle looping |
| **+**, **−** | Adjust application volume |
| **N** | Cycle through Windows audio outputs |
| **M** | Reduce motion and flashing |
| **F5** | Reload `mapping.toml` from the working directory |

## Font

The bundled Ubuntu Mono regular font is distributed under the [Ubuntu Font Licence 1.0](assets/fonts/UFL.txt). [Upstream font files](https://github.com/google/fonts/tree/main/ufl/ubuntumono)
