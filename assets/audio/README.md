# Luminal audio

## Adaptive music and mission cues

Each fleet has a stereo, 24 kHz score. Three synchronized parts share one
playback position per fleet. The music responds to movement and pressure
from the player's received picture. Changing tabs crossfades the current
mix into the selected fleet over 1.25 seconds. A fully faded piece holds its
place until selected again. Deploying or retrying keeps that clock running.

| Fleet and piece | Foundation | Movement | Pressure | Bar length |
| --- | --- | --- | --- | --- |
| Luminal — Drift | ambient | drift | undertow | 3.5 s |
| Grim Dark — Iron Litany | vesper-nave | vesper-chant | vesper-march | 4 s |
| Imperium — The Meridian Run | kestrel-watch | kestrel-rigging | kestrel-drums | 3 s |
| Culture — The Long Afternoon | reach-sky | reach-harp | reach-tide | 3 s |

The game embeds all music. To regenerate audio from the repository root,
use the following commands.

- `python3 scripts/generate-score.py` uses the Python standard library to
  generate Luminal's two companion WAV parts and the four fixed-pitch cues
  for departure, crew transfer, victory and defeat. The original ambient
  recording is preserved.
- `uv run scripts/generate-fleet-music.py` renders the other nine parts as
  lossless FLAC. Add `vesper`, `kestrel` or `reach` to render one fleet.
  The script pins NumPy and SciPy and requires FFmpeg on PATH. It synthesizes
  the instruments and choir, wraps the stereo room tails through the loop
  and balances the parts by integrated loudness. No samples or API keys
  are needed for these three scores.

## Original bed and effects

Generated on 2026-09-27 with Curds 0.6.0 (upstream `bbdffe7`). No credentials
are needed to play these embedded assets; the private Curds configuration is
outside the repository.

- Effects: Replicate `stability-ai/stable-audio-2.5`, via
  `curds -no-tui -provider replicate -model sfx -duration 1|2 -prompt … -output …wav`.
  Eight distinct prompts requested a quiet tactile click, two-note contact cue,
  hollow sonar ping, contained launch whoosh, short beam discharge, muffled
  metallic impact, compact distant explosion, and restrained three-note alert.
  All exclude speech, music, and harsh/continuous alarms.
- Music: Replicate `elevenlabs/music`, via
  `curds -no-tui -provider replicate -model music -duration 60 -prompt … -output …wav`.
  Prompt: looping ambient science-fiction background; no beat, drums,
  percussion or pulse; slowly evolving orchestral/synth pads and distant
  wordless choir-like textures; restrained cosmic awe and gentle tension;
  no speech, lyrics, demanding melody, or dramatic stingers.

Effects have leading silence removed, are limited to one second, normalized
to -24 LUFS / -9 dBTP then attenuated by 0.7, faded out, and stored as mono
24 kHz PCM WAV. The 60-second music render is turned into a 56-second loop:
the last four seconds crossfade into the first four, followed continuously by
the middle section. Music is normalized to -28 LUFS / -9 dBTP, attenuated by
0.7, and stored as stereo 24 kHz PCM WAV.

Playback defaults: effects 35%, music 25%, with quieter UI/beam/ping gains.
The UI offers separate sliders and a global mute. Effect playback is capped
at six voices, with wall-clock cooldowns and no backlog at high game speeds.
Combat cues come only from the received player view, preserving light delays.
Music has a two-second initial fade-in. Audio device failure is nonfatal.

The contact cue was replaced on 2026-09-29 by the original synthesized warning
in `scripts/generate-contact-audio.py`: two low, descending bell strikes,
1.8 seconds, mono 24 kHz PCM, peak 0.24. It has priority over routine weapon
sounds and can replace an occupied voice; its two-second cooldown still applies.
The same script generates `contact-lost.wav`, a softer, falling 0.95-second
bell when a live track fades. A fresh sighting brings back the acquisition
cue. Quiet detections suppress both sounds.
The script also generates `launch-flash.wav`. Two quick rising notes announce
a visible launch. The longer alarm plays when a group of incoming missiles
appears near the player's ship.
The spinal cue is likewise generated locally by `scripts/generate-spinal-audio.py`.

## Effects resynthesized, 18 November 2026

`scripts/generate-sfx.py` (Python standard library only, deterministic) makes
`click`, `ping`, `pd`, `spinal`, `explosion`, `jump-spool`, `jump` and the
`drive` loop: stereo, 48 kHz, as long as each sound needs, peak-normalized to
0.24. After a listen the operator kept the earlier Curds renders of `launch`,
`beam`, `impact` and `alert`, and a separate hull-hit sound was tried and
dropped. `contact.wav` and `ambient.wav` are unchanged.
`generate-spinal-audio.py` is superseded: the spinal recipe keeps its bass
drop, sweep and crack, with a hull ring and a stereo tail added.

Playback:

- A sound leans toward where its light arrived on the plot, at most 70% to one
  side. Interface sounds and the contact and alert tones stay centred. Mono
  clips are spread to both speakers first.
- Physical sounds vary by about ±4.5% in pitch and up to 1.3 dB in level from
  one play to the next. Signals (click, contact, alert) never vary.
- Point defence no longer shares the beam sound. Jump spool, departure and
  arrival have cues.
- A heavy hit on the command ship plays the alert and the hit together.
  Contact and alert no longer hold back the sound that follows them.
- The drive loop follows the command ship's thrust, fading in and rising
  slightly in pitch. It is silent when coasting, paused or muted.
- Six voices instead of four. Cooldowns and the no-backlog rule are unchanged.
  With the drive and the music, every peak would have to coincide at a full
  effects slider to reach full scale; four voices could not get there at all.

The synthesized recipes were checked by level, length, loop seam and
spectrogram, and then by the operator's ear for the four reverted above. The
rest still want a listen in play.
