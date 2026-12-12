//! Two different reports on the plot. A visible launch says nothing about
//! who was targeted. Only a closing track can start the incoming warning.
use super::*;

const FLASH_SECONDS: f64 = 5.;
const REACTION_SECONDS: f64 = 4.;
const REACTION_WARP: f64 = 10.;

#[derive(Clone, Copy, Debug)]
pub(super) struct Incoming {
    count: usize,
    nearest: f64,
}

pub(super) fn incoming(view: &View, ship: &BodyView) -> Option<Incoming> {
    let mut count = 0;
    let mut nearest = f64::INFINITY;
    for c in &view.contacts {
        if !c.resolved_missile || c.resolved_interceptor || c.stale {
            continue;
        }
        let Some(t) = &c.track else { continue };
        let distance = t.pos - ship.pos;
        // An ally's remote marker can be moving in our direction from
        // across the system. Reserve the alarm for our local patch of sky.
        let range = distance.length();
        if range <= params::MISSILE_SIGHT_LS.value * LIGHT_SECOND
            && (t.vel - ship.vel).dot(distance) < 0.
        {
            count += 1;
            nearest = nearest.min(range);
        }
    }
    (count > 0).then_some(Incoming { count, nearest })
}

#[derive(Default)]
pub(super) struct Warning {
    last_report: Option<f64>,
    flash: Option<(String, f64)>,
    inbound: Option<Incoming>,
    reaction_left: f64,
}

impl Warning {
    fn observe(&mut self, v: &View, log: &mut TacticalLog, dt: f64) -> Option<audio::Cue> {
        let previous = self.inbound;
        self.inbound = v
            .bodies
            .iter()
            .find(|b| b.controllable && b.kind == BodyKind::Ship)
            .and_then(|ship| incoming(v, ship));
        let mut cue = None;
        if !v.paused {
            self.reaction_left = (self.reaction_left - dt).max(0.);
        }
        if let Some((_, left)) = &mut self.flash {
            *left -= dt;
            if *left <= 0. {
                self.flash = None;
            }
        }
        // The first picture may already contain a long history after a pre-run.
        let last = self
            .last_report
            .get_or_insert(v.time - 2. * params::SENSOR_FRAME_S.value);
        let since = *last;
        for (&id, &at) in &v.launch_flares {
            if at <= since {
                continue;
            }
            *last = last.max(at);
            let label = v
                .contacts
                .iter()
                .find(|c| c.id == id)
                .map_or_else(|| id.to_string(), contact_label);
            let text = format!("LAUNCH FLASH  ·  {label}");
            log.push(format!("flash-{}", id.0), text.clone(), pal().warm, at);
            if self.inbound.is_none() && at >= *last {
                self.flash = Some((text, FLASH_SECONDS));
                cue = Some(audio::Cue::LaunchFlash);
            }
        }
        if let Some(wave) = self.inbound {
            self.flash = None;
            if previous.is_none() {
                self.reaction_left = REACTION_SECONDS;
                log.push("incoming".into(), wave.label(), DANGER, v.time);
                cue = Some(audio::Cue::Alert);
            }
        } else {
            self.reaction_left = 0.;
        }
        cue
    }

    pub(super) fn warp_limit(&self) -> f64 {
        if self.reaction_left > 0. {
            REACTION_WARP
        } else {
            f64::INFINITY
        }
    }

    pub(super) fn rect(&self, banner: Rect, v: &View) -> Option<Rect> {
        if v.outcome.is_some() || (self.flash.is_none() && self.inbound.is_none()) {
            return None;
        }
        let offset = if v.flare_until.is_some() { 26. } else { 6. };
        Some(Rect::from_min_size(
            banner.left_bottom() + EVec2::new(0., offset),
            EVec2::new(banner.width().min(310.), 29.),
        ))
    }

    pub(super) fn draw(&self, p: &egui::Painter, r: Rect) {
        let (text, color) = if let Some(wave) = self.inbound {
            (wave.label(), DANGER)
        } else if let Some((text, _)) = &self.flash {
            (text.clone(), pal().warm)
        } else {
            return;
        };
        p.rect_filled(r, 3., pal().background.gamma_multiply(0.94));
        p.rect_filled(r, 3., color.gamma_multiply(0.10));
        p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(3., color));
        let center = r.left_center() + EVec2::new(17., 0.);
        p.circle_stroke(center, 7., Stroke::new(1.2, color));
        p.text(center, egui::Align2::CENTER_CENTER, "!", mono(12.), color);
        let mut label = r;
        label.min.x += 32.;
        label.max.x -= 8.;
        deck::caption(p, label, r.height() / 2., text, mono(12.), color);
    }
}

impl Incoming {
    fn label(self) -> String {
        let noun = if self.count == 1 {
            "MISSILE"
        } else {
            "MISSILES"
        };
        format!(
            "{} {noun} INBOUND  ·  {}",
            self.count,
            fmt_distance(self.nearest)
        )
    }
}

impl LuminalApp {
    pub(super) fn warn_of_missiles(&mut self, view: &mut View, dt: f64) {
        if view.outcome.is_some() || self.own_faction().is_none() {
            return;
        }
        if let Some(cue) = self.warning.observe(view, &mut self.tactical_log, dt) {
            self.audio.play(cue);
        }
        // Apply the ceiling on the very frame of discovery. Waiting for the
        // next 100 ms AUTO update can cost an entire approach at 1000×.
        let limit = self.warning.warp_limit();
        if self.auto_speed && view.warp > limit && !self.session.waiting_for_event() {
            let _ = self.session.command(self.role, Command::SetWarp(limit));
            view.warp = limit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luminal_core::session::TrackView;

    fn flight() -> (LuminalApp, View) {
        let app = LuminalApp::new_with_class(ShipClass::Frigate);
        let mut v = app.session.view(app.role);
        v.paused = false;
        let ship = v.bodies.iter().find(|b| b.controllable).unwrap();
        let mut c = v.contacts[0].clone();
        c.resolved_missile = true;
        c.resolved_kind = Some(BodyKind::Missile);
        c.track = Some(TrackView {
            pos: ship.pos + Vec2::new(36. * LIGHT_SECOND, 0.),
            vel: ship.vel - Vec2::new(1., 0.),
            accel: Vec2::ZERO,
            cov: [[0.; 2]; 2],
            updated_at: v.time,
            velocity_sigma: 0.,
            updates: 1,
        });
        v.contacts = vec![c];
        (app, v)
    }

    #[test]
    fn a_fast_frame_keeps_the_flash_and_one_alarm_covers_the_whole_group() {
        let (_, mut v) = flight();
        let first = v.contacts.remove(0);
        let mut log = TacticalLog::default();
        let mut warning = Warning::default();
        assert_eq!(warning.observe(&v, &mut log, 0.), None);
        v.time += 100.;
        v.launch_flares.insert(ContactId(12), v.time - 90.);
        assert_eq!(
            warning.observe(&v, &mut log, 0.1),
            Some(audio::Cue::LaunchFlash)
        );
        assert!(warning.flash.is_some());
        assert!(warning.warp_limit().is_infinite());
        assert_eq!(warning.observe(&v, &mut log, 0.1), None);
        v.contacts.push(first.clone());
        assert_eq!(warning.observe(&v, &mut log, 0.1), Some(audio::Cue::Alert));
        assert!(warning.flash.is_none());
        v.contacts.push(ContactView {
            id: ContactId(34),
            ..first
        });
        assert_eq!(warning.observe(&v, &mut log, 1.), None);
        assert_eq!(warning.inbound.unwrap().count, 2);
        assert_eq!(warning.reaction_left, REACTION_SECONDS - 1.);
        v.paused = true;
        warning.observe(&v, &mut log, 10.);
        assert_eq!(warning.warp_limit(), 10.);
        v.paused = false;
        warning.observe(&v, &mut log, 3.);
        assert!(warning.warp_limit().is_infinite());
        assert_eq!(log.history.len(), 2);
        v.contacts.clear();
        warning.observe(&v, &mut log, 0.1);
        assert!(warning.inbound.is_none() && warning.flash.is_none());
    }

    #[test]
    fn confirmation_caps_auto_on_the_first_frame_and_respects_manual_warp() {
        for auto in [true, false] {
            let (mut app, mut v) = flight();
            app.session
                .command(app.role, Command::SetWarp(1000.))
                .unwrap();
            app.auto_speed = auto;
            v.warp = 1000.;
            app.warn_of_missiles(&mut v, 0.1);
            assert_eq!(v.warp, if auto { 10. } else { 1000. });
            assert_eq!(app.session.view(app.role).warp, v.warp);
            assert_eq!(app.auto_speed, auto);
        }
    }

    #[test]
    fn interceptors_stale_and_receding_markers_cannot_mask_an_incoming_alert() {
        let (_, mut v) = flight();
        let mut watch = bridge::Watch::default();
        watch.enabled = true;
        let mut warning = Warning::default();
        let mut log = TacticalLog::default();
        v.contacts[0].resolved_interceptor = true;
        assert!(!watch.update(&v, false));
        assert_eq!(warning.observe(&v, &mut log, 0.), None);
        v.contacts[0].resolved_interceptor = false;
        v.contacts[0].track.as_mut().unwrap().pos.x += AU;
        assert!(!watch.update(&v, false));
        assert_eq!(warning.observe(&v, &mut log, 0.), None);
        v.contacts[0].track.as_mut().unwrap().pos.x -= AU;
        v.contacts[0].stale = true;
        assert_eq!(warning.observe(&v, &mut log, 0.), None);
        v.contacts[0].stale = false;
        v.contacts[0].track.as_mut().unwrap().vel.x += 2.;
        assert!(!watch.update(&v, false));
        assert_eq!(warning.observe(&v, &mut log, 0.), None);
        v.contacts[0].track.as_mut().unwrap().vel.x -= 2.;
        assert!(watch.update(&v, false));
        assert_eq!(warning.observe(&v, &mut log, 0.), Some(audio::Cue::Alert));
        assert!(!watch.update(&v, false));
    }
}
