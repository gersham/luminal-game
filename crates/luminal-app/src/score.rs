//! Each fleet has its own tempo. Keep its three parts on a single stereo clock
//! and crossfade between fleets in the audio callback, independent of frame rate.
use super::*;
use luminal_core::world::rescue::{Rescue, Status};
use rodio::{Decoder, OutputStream, Sink, Source};
use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicUsize, Ordering},
    },
    time::Duration,
};
use theme::Theme;

const RATE: u32 = 24_000;
const FADE_FRAMES: u32 = RATE * 5 / 4;
const MENU: [f32; 3] = [1., 0.54, 0.];
const FLEETS: usize = Theme::ALL.len();

impl Theme {
    pub(super) fn music_title(self) -> &'static str {
        match self {
            Self::Luminal => "Drift",
            Self::GrimDark => "Iron Litany",
            Self::Imperium => "The Meridian Run",
            Self::Culture => "The Long Afternoon",
        }
    }

    /// Foundation, movement and pressure, in that order.
    fn stems(self) -> [&'static [u8]; 3] {
        match self {
            Self::Luminal => [
                include_bytes!("../../../assets/audio/ambient.wav"),
                include_bytes!("../../../assets/audio/drift.wav"),
                include_bytes!("../../../assets/audio/undertow.wav"),
            ],
            Self::GrimDark => [
                include_bytes!("../../../assets/audio/vesper-nave.flac"),
                include_bytes!("../../../assets/audio/vesper-chant.flac"),
                include_bytes!("../../../assets/audio/vesper-march.flac"),
            ],
            Self::Imperium => [
                include_bytes!("../../../assets/audio/kestrel-watch.flac"),
                include_bytes!("../../../assets/audio/kestrel-rigging.flac"),
                include_bytes!("../../../assets/audio/kestrel-drums.flac"),
            ],
            Self::Culture => [
                include_bytes!("../../../assets/audio/reach-sky.flac"),
                include_bytes!("../../../assets/audio/reach-harp.flac"),
                include_bytes!("../../../assets/audio/reach-tide.flac"),
            ],
        }
    }
}

struct Targets {
    fleet: AtomicUsize,
    levels: [AtomicU32; 3],
}

impl Targets {
    fn new(theme: Theme) -> Self {
        Self {
            fleet: AtomicUsize::new(theme as usize),
            levels: MENU.map(|gain| AtomicU32::new(gain.to_bits())),
        }
    }
}

struct Piece {
    // Decode once, outside the audio callback. Store the original 16-bit samples
    // so switching never allocates, reopens a decoder or waits on a disk read.
    parts: [Box<[i16]>; 3],
    cursor: usize,
}

impl Piece {
    fn decode(theme: Theme) -> Option<Self> {
        let [bed, motion, pressure] = theme.stems().map(|bytes| {
            let source = Decoder::try_from(Cursor::new(bytes)).ok()?;
            if source.channels() != 2 || source.sample_rate() != RATE {
                return None;
            }
            let pcm: Box<[i16]> = source.map(|x| (x * 32768.) as i16).collect();
            (!pcm.is_empty() && pcm.len().is_multiple_of(2)).then_some(pcm)
        });
        Some(Self {
            parts: [bed?, motion?, pressure?],
            cursor: 0,
        })
    }

    fn add_frame(&mut self, out: &mut [f32; 2], levels: [f32; 3], gain: f32) {
        for (part, level) in self.parts.iter().zip(levels) {
            let i = self.cursor % part.len();
            let weight = gain * level / 32768.;
            out[0] += part[i] as f32 * weight;
            out[1] += part[i + 1] as f32 * weight;
        }
        self.cursor = (self.cursor + 2) % self.parts[0].len();
    }
}

struct Crossfade {
    selected: usize,
    start: [f32; FLEETS],
    power: [f32; FLEETS],
    elapsed: u32,
}

impl Crossfade {
    fn new(selected: usize) -> Self {
        let mut power = [0.; FLEETS];
        power[selected] = 1.;
        Self {
            selected,
            start: power,
            power,
            elapsed: FADE_FRAMES,
        }
    }

    fn advance(&mut self, selected: usize) {
        if selected != self.selected {
            // A second tab change can arrive before the first fade has finished.
            // Start at the exact mix currently reaching the speakers.
            self.start = self.power;
            self.selected = selected;
            self.elapsed = 0;
        }
        if self.elapsed < FADE_FRAMES {
            self.elapsed += 1;
            let t = self.elapsed as f32 / FADE_FRAMES as f32;
            let blend = t * t * (3. - 2. * t);
            self.power = self.start.map(|p| p * (1. - blend));
            self.power[selected] += blend;
        }
    }
}

struct Score {
    pieces: Vec<Piece>,
    targets: Arc<Targets>,
    levels: [f32; 3],
    fade: Crossfade,
    right: Option<f32>,
}

impl Score {
    fn new(targets: Arc<Targets>) -> Option<Self> {
        let pieces = Theme::ALL
            .into_iter()
            .map(Piece::decode)
            .collect::<Option<_>>()?;
        Some(Self {
            pieces,
            fade: Crossfade::new(targets.fleet.load(Ordering::Relaxed)),
            targets,
            levels: MENU,
            right: None,
        })
    }

    fn frame(&mut self) -> [f32; 2] {
        for (gain, target) in self.levels.iter_mut().zip(&self.targets.levels) {
            let target = f32::from_bits(target.load(Ordering::Relaxed));
            let rate = if target > *gain {
                1. / 18_000.
            } else {
                1. / 44_000.
            };
            if (target - *gain).abs() < 1e-7 {
                *gain = target;
            } else {
                *gain += (target - *gain) * rate;
            }
        }
        self.fade
            .advance(self.targets.fleet.load(Ordering::Relaxed));
        let mut out = [0.; 2];
        for (piece, power) in self.pieces.iter_mut().zip(self.fade.power) {
            if power > 0. {
                piece.add_frame(&mut out, self.levels, power.sqrt());
            }
        }
        out
    }
}

impl Iterator for Score {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        let [left, right] = self.frame();
        self.right = Some(right);
        Some(left)
    }
}

impl Source for Score {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub(super) struct Music {
    sink: Sink,
    targets: Arc<Targets>,
}

impl Music {
    pub fn open(stream: &OutputStream, theme: Theme) -> Option<Self> {
        let targets = Arc::new(Targets::new(theme));
        let track = Score::new(targets.clone())?;
        let sink = Sink::connect_new(stream.mixer());
        sink.set_volume(0.25);
        sink.append(track.fade_in(Duration::from_secs(2)));
        Some(Self { sink, targets })
    }
    pub fn select(&self, theme: Theme) {
        self.targets.fleet.store(theme as usize, Ordering::Relaxed);
    }
    pub fn menu(&self) {
        self.mix(MENU);
    }
    pub fn mix(&self, levels: [f32; 3]) {
        for (v, t) in levels.into_iter().zip(&self.targets.levels) {
            t.store(v.to_bits(), Ordering::Relaxed);
        }
    }
    pub fn set_volume(&self, v: f32) {
        self.sink.set_volume(v);
    }
}

/// A hit has a wall-clock tail even at high warp. No truth or remote clocks.
pub(super) fn levels(view: &View, own: Option<BodyId>, recent: bool, quiet: bool) -> [f32; 3] {
    if view.outcome.is_some() {
        return [0.68, 0., 0.];
    }
    if view.paused {
        return [0.82, 0.08, 0.];
    }
    let ship = own.and_then(|id| view.bodies.iter().find(|b| b.id == id));
    let hot = ship.is_some_and(|b| b.thermal.heat_fraction() >= 0.8);
    let mut pressure: f32 = if hot || recent { 1. } else { 0. };
    let mut motion: f32 = if ship.is_some_and(|b| b.thrust.length() > 0.001) {
        0.28
    } else {
        0.
    };
    if let Some(r) = &view.rescue {
        motion = 0.65;
        let remaining = r
            .boats
            .iter()
            .filter(|b| b.status(view.time) == Status::Waiting)
            .map(|b| b.air_until - view.time)
            .fold(Rescue::CLOSES - view.time, f64::min);
        pressure = pressure.max((1.0 - remaining as f32 / 1500.0).clamp(0., 1.));
        if r.boats.iter().any(|b| b.docking_since.is_some()) {
            pressure = 0.;
        }
    }
    if !quiet {
        for c in view.contacts.iter().filter(|c| !c.stale && !c.decoy) {
            motion = motion.max(if c.track.is_some() { 0.7 } else { 0.42 });
            if c.resolved_missile && !c.resolved_interceptor {
                pressure = 1.;
            }
            if let (Some(track), Some(ship)) = (&c.track, ship) {
                let range = (track.pos - ship.pos).length() / AU;
                pressure = pressure.max((1. - range as f32 / 0.7).max(0.));
            }
        }
    }
    [
        1. - pressure * 0.43,
        motion.max(0.4 * pressure),
        pressure * 0.93,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_loop_on_the_same_downbeat() {
        let mut seen = BTreeSet::new();
        for (theme, durations) in
            Theme::ALL
                .into_iter()
                .zip([[56, 56, 14], [64, 64, 16], [72, 72, 12], [72, 72, 24]])
        {
            let piece = Piece::decode(theme).unwrap();
            for (pcm, secs) in piece.parts.iter().zip(durations) {
                assert_eq!(pcm.len(), secs * 48_000);
                assert_eq!(piece.parts[0].len() % pcm.len(), 0);
                assert!(
                    seen.insert(pcm[..48000].to_vec()),
                    "distinct openings for each part"
                );
                let peak = pcm.iter().map(|x| x.unsigned_abs()).max().unwrap();
                assert!((600..5243).contains(&peak), "{theme:?} {secs}s peak {peak}");
                for channel in 0..2 {
                    let seam = pcm[channel].abs_diff(pcm[pcm.len() - 2 + channel]);
                    assert!(seam < 328, "{theme:?} {secs}s stem step {seam}");
                }
            }
        }
    }

    #[test]
    fn rapid_reselections_crossfade_from_the_live_mix() {
        let mut fade = Crossfade::new(0);
        for selected in [1, 3, 2, 1, 0, 2] {
            for _ in 0..FADE_FRAMES / 4 {
                let before = fade.power;
                fade.advance(selected);
                assert!((fade.power.iter().sum::<f32>() - 1.).abs() < 1e-5);
                for (x, y) in before.into_iter().zip(fade.power) {
                    assert!((x.sqrt() - y.sqrt()).abs() < 0.0005);
                }
            }
        }
        for _ in 0..FADE_FRAMES {
            fade.advance(2);
        }
        assert_eq!(fade.power, [0., 0., 1., 0.]);
    }

    #[test]
    fn inactive_fleets_hold_position_and_tab_changes_keep_stereo_pairs_together() {
        let targets = Arc::new(Targets::new(Theme::Culture));
        let mut score = Score::new(targets.clone()).unwrap();
        let mut peak = 0f32;
        for theme in [
            Theme::Culture,
            Theme::GrimDark,
            Theme::Imperium,
            Theme::Luminal,
            Theme::Culture,
        ] {
            let index = theme as usize;
            targets.fleet.store(index, Ordering::Relaxed);
            for _ in 0..FADE_FRAMES {
                for sample in score.frame() {
                    peak = peak.max(sample.abs());
                }
            }
            assert_eq!(score.fade.power[index], 1.);
            let cursors: Vec<_> = score.pieces.iter().map(|p| p.cursor).collect();
            let l = score.next().unwrap();
            targets.fleet.store((index + 1) % FLEETS, Ordering::Relaxed);
            let r = score.next().unwrap();
            assert!(l.is_finite() && r.is_finite());
            for (i, old) in cursors.into_iter().enumerate() {
                assert_eq!(
                    score.pieces[i].cursor,
                    if i == index { old + 2 } else { old }
                );
            }
        }
        assert!(peak > 0.02 && peak < 0.48);
    }

    #[test]
    fn pressure_tracks_the_received_picture_and_recedes_at_pause() {
        let app = LuminalApp::new_with_class(ShipClass::Destroyer);
        let mut v = app.session.view(app.role);
        v.paused = false;
        let id = Some(BodyId(1));
        let search = levels(&v, id, false, false);
        assert!(search[1] > 0.0 && search[2] == 0.0);
        assert_eq!(levels(&v, id, false, true)[2], 0.);
        assert!(levels(&v, id, true, false)[2] > 0.8);
        v.paused = true;
        assert_eq!(levels(&v, id, true, false)[2], 0.);
    }
}
