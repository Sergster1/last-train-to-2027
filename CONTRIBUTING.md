# Helping

- Small fix: open a pull request. Something bigger: open an issue first, so nobody builds it twice.
- One change per pull request, with a sentence on why and how you checked it.
- Run the tests of the part you changed: `cargo test --release` in `screen/`, `echo/` or `platform-camera/`; `python -m unittest discover -s tests` in `camera-server/` (needs FFmpeg).
- The screen must stay under 8 ms per frame on one core: `radio-screen --bench 10`.
- Never put keys, server addresses, thread archives or pictures of people into a commit.
- A new landmark: a picture in `assets/layers/` in the style of the others, made by you or free to share, and its place in `assets/stops.json`.
