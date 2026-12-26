# Recording terminal captures

Record the CRT terminal client with asciinema. Convert the recording to a GIF with
`just term-capture` and check every frame for private information before sharing.

## Requirements

- The terminal client built with `cargo build --locked --release --bin crt`
- [asciinema](https://docs.asciinema.org/) to record
- [agg](https://github.com/asciinema/agg) to render the recording
- [uv](https://docs.astral.sh/uv/) to run `just term-capture`

## Record

1. Set the terminal size to at least 56 columns and 21 rows.
2. Use a fresh directory for recordings and saves. Run from the project root.

   ```sh
   capture=$(mktemp -d)
   asciinema rec -c "timeout -k 10s 600 target/release/crt --campaign --seed 42 --save '$capture/before.json'" "$capture/before.cast"
   ```

3. Reproduce the behavior, then quit with `Q`. Record `after.cast` and use a separate
   `after.json` with the same seed after the fix.

## Make the GIF

Run the `just term-capture` commands from the repository root.

```sh
just term-capture render $capture/before.cast $capture/before.gif
```

The GIF plays at 2x speed. Pauses longer than 1 s become 0.5 s.

Drag the GIF into the PR description or a comment. The GIF must be 10 MB or smaller.

## Add captions

To cut the game start and show a caption for each step:

1. Save each frame of the GIF as a PNG file:

   ```sh
   just term-capture frames $capture/before.gif $capture/before-frames/
   ```

2. Open the PNG files in an image viewer. Find the first frame of each step and the last frame to
   keep. The frame number is the PNG file name.
3. Write the steps to `$capture/scenes.json`. `color` is optional and can be `red` or `green`.

   ```json
   [
     { "start": 40, "caption": "enable UPS charging" },
     { "start": 67, "caption": "next turn: invalid ammo error", "color": "red" }
   ]
   ```

4. Make the captioned GIF. Give the number of the last frame to keep with `--last`:

   ```sh
   just term-capture encode $capture/before.gif $capture/before-captioned.gif --scenes $capture/scenes.json --last 80
   ```

   The GIF starts at the first step and ends at the `--last` frame. The last frame of each step
   stays on screen for 2 s, and the last frame of the GIF stays for 6 s.
