# Picture House

An intro video, then a room with a TV playing a video on its screen. Both
are [Video Players](../../../docs/wiki/oberon/video.md).

```console
cargo run -p oberon --release examples/oberon/picture_house/level.ron
```

Press **Play**. The intro (`videos/intro.webm`, with sound) fills the view;
any key or click skips it. Then the Projectionist's script
(`scripts/projectionist.py`) hands you the TV:

| Key | Does |
|---|---|
| P | pauses and resumes the TV (`entity.video.pause()` / `resume()`) |
| B | jumps the TV back to the start (`entity.video.seek(0)`) |
| I | runs the intro again, as a cutscene (`entity.video.play()`) |

| Entity | Video Player |
|---|---|
| Intro | `videos/intro.webm`, **Show: Full Screen**, Play On Start, Skippable, Fit: Contain |
| Screen | `videos/tv.webm`, **Show: On Mesh**, Play On Start, Loop |

Things to try:

- Select **Screen** and set its **Show** to Full Screen. Now the TV video
  covers everything instead.
- Untick **Skippable** on Intro: the player has to watch it.
- Drag `videos/intro.webm` from the Files panel onto **TV Stand** in the
  Hierarchy: it gets a Video Player showing the intro on its mesh. Drag a
  video into the scene view instead for a new full-screen one.

The videos were made with ffmpeg (SVT-AV1 for the picture, Vorbis for the
sound), from its built-in test sources:

```console
ffmpeg -f lavfi -i "gradients=s=640x360:c0=0x101830:c1=0x402048:d=5:speed=0.02:r=24" \
  -f lavfi -i "aevalsrc='0.25*(sin(2*PI*220*t)+sin(2*PI*277.18*t)+sin(2*PI*329.63*t))/3*min(t/1.5\,1)':s=22050:d=5" \
  -vf "drawtext=fontfile=PressStart2P-Regular.ttf:text='PICTURE HOUSE':fontsize=32:fontcolor=white:x=(w-tw)/2:y=(h-th)/2,fade=t=in:d=0.8,fade=t=out:st=4.2:d=0.8" \
  -af "afade=t=out:st=4:d=1" -t 5 \
  -c:v libsvtav1 -crf 40 -pix_fmt yuv420p -c:a libvorbis videos/intro.webm

ffmpeg -f lavfi -i "life=s=64x48:mold=6:r=8:ratio=0.15:seed=7:life_color=#7cf0b4" \
  -vf "scale=256:192:flags=neighbor" -t 4 \
  -c:v libsvtav1 -crf 44 -pix_fmt yuv420p -an videos/tv.webm
```

`build_level.py` writes the scene.

```console
python examples/oberon/picture_house/build_level.py
pytest examples/oberon/picture_house/tests
```
