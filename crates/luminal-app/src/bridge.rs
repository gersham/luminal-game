//! Mission reminders and shortcuts. All live measurements use the received view.
use super::*;

pub(super) fn banner_rect(plot: Rect) -> Rect {
    Rect::from_min_size(
        plot.min + EVec2::new(21., 18.),
        EVec2::new((plot.width() - 252.).clamp(220., 375.), 47.),
    )
}

impl LuminalApp {
    pub(super) fn next_event(&mut self) {
        self.auto_speed = false;
        self.watch.reason = None;
        if self.session.waiting_for_event() {
            self.command(Command::SetPaused(true));
        } else {
            self.session.advance_to_next_event(self.role);
        }
    }

    /// Cycle even if several estimates are too close to pick apart at this zoom.
    pub(super) fn cycle_contact(&mut self, reverse: bool) {
        let view = self.session.view(self.role);
        let mut ids: Vec<_> = view
            .contacts
            .iter()
            .filter(|c| selectable_track(c))
            .map(|c| c.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        ids.sort_unstable();
        if reverse {
            ids.reverse();
        }
        let index = ids
            .iter()
            .position(|&id| self.inspected == Some(Selection::Contact(id)))
            .map_or(0, |i| (i + 1) % ids.len());
        self.select_object(Selection::Contact(ids[index]), &view);
    }

    pub(super) fn mission_banner(&self, p: &egui::Painter, r: Rect, v: &View) {
        let Some(goal) = &v.objective else {
            return;
        };
        let escort = || {
            if let Some(charge) = v.bodies.iter().find(|b| b.id == goal.protect) {
                let remaining = fmt_distance((goal.center - charge.pos).length());
                if self.chosen_scenario == Scenario::Convoy {
                    format!("Protect the lead transport   ·   {remaining} to go")
                } else {
                    format!("Get the transport home   ·   {remaining} to go")
                }
            } else {
                "Protect the transport".into()
            }
        };
        let line = match self.chosen_scenario.token() {
            "escort" | "convoy" => escort(),
            "raid" if goal.prize_taken => "Station down. Withdraw before relief arrives.".into(),
            "raid" => "Destroy the station and withdraw".into(),
            "hide" => "Stop the frigate reaching the hunting ground".into(),
            "relief" => "Defeat the raiders. Keep the destroyer alive.".into(),
            "armada" => "Break the opposing fleet. Protect your flagship.".into(),
            "last" => "Defeat your pursuer or withdraw".into(),
            "lifeline" => {
                if v.rescue.is_some_and(|r| r.aboard() == r.boats.len()) {
                    "All crews aboard   ·   Reach the gate".into()
                } else if v.rescue.is_some_and(|r| r.aboard() >= 2) {
                    "Gate open   ·   Extract or go back for survivors".into()
                } else {
                    "Recover two crews and reach the gate".into()
                }
            }
            _ => goal.name.clone(),
        };
        let p = p.with_clip_rect(r);
        p.rect_filled(r, 3., pal().background.gamma_multiply(0.66));
        p.line_segment(
            [r.left_top(), r.left_bottom()],
            Stroke::new(3., pal().accent),
        );
        let mut header = format!(
            "{}    /    {}",
            self.theme.star_name().to_uppercase(),
            self.chosen_scenario.name().to_uppercase()
        );
        if let Some(timer) = escape_clock_label(v) {
            header.push_str(&format!("    {timer}"));
        }
        deck::caption(
            &p,
            r.shrink2(EVec2::new(13., 0.)),
            12.,
            header,
            mono(11.),
            pal().accent,
        );
        deck::caption(
            &p,
            r.shrink2(EVec2::new(13., 0.)),
            32.,
            line,
            egui::FontId::proportional(15.),
            pal().text_hi,
        );
    }
}

/// Compare successive received pictures, including during normal-speed play.
/// Only report the leading edge of a condition. Long-lived tracks and bursts
/// of damage should let the player resume without pausing again immediately.
#[derive(Default)]
pub(super) struct Watch {
    pub enabled: bool,
    previous: Option<Snapshot>,
    pub(super) reason: Option<&'static str>,
}
#[derive(Default, Clone, Copy)]
struct Snapshot {
    contact: bool,
    incoming: bool,
    critical: bool,
    damaged: bool,
    aboard: usize,
    lost: usize,
}
impl Snapshot {
    fn new(v: &View) -> Self {
        let ship = v
            .bodies
            .iter()
            .find(|b| b.kind == BodyKind::Ship && b.controllable);
        Self {
            contact: v
                .contacts
                .iter()
                .any(|c| !c.stale && !c.decoy && !c.resolved_missile && c.track.is_some()),
            incoming: v.contacts.iter().any(|c| !c.stale && c.resolved_missile),
            critical: ship.is_some_and(|b| b.thermal.heat_fraction() >= 0.9),
            damaged: ship.is_some_and(|b| b.damage.damage.hull < b.damage.damage.hull_max),
            aboard: v.rescue.map_or(0, |r| r.aboard()),
            lost: v.rescue.map_or(0, |r| {
                r.boats
                    .iter()
                    .filter(|b| b.status(v.time) == luminal_core::world::rescue::Status::Lost)
                    .count()
            }),
        }
    }
    fn change(self, old: Self) -> Option<&'static str> {
        if self.aboard > old.aboard {
            Some("CREW ABOARD")
        } else if self.lost > old.lost {
            Some("SIGNAL LOST")
        } else if self.damaged && !old.damaged {
            Some("HULL DAMAGED")
        } else if self.incoming && !old.incoming {
            Some("MISSILE DETECTED")
        } else if self.critical && !old.critical {
            Some("HEAT AT 90%")
        } else if self.contact && !old.contact {
            Some("CONTACT LOCATED")
        } else {
            None
        }
    }
}
impl Watch {
    pub fn update(&mut self, view: &View, waiting: bool) -> bool {
        if !self.enabled || view.outcome.is_some() {
            self.previous = None;
            self.reason = None;
            return false;
        }
        let now = Snapshot::new(view);
        let old = self.previous.replace(now);
        if view.paused {
            return false;
        }
        self.reason = old.filter(|_| !waiting).and_then(|old| now.change(old));
        self.reason.is_some()
    }
}

impl LuminalApp {
    pub(super) fn toggle_sound(&mut self) {
        self.audio.muted = !self.audio.muted;
        self.audio.settings_changed();
    }
}
pub(super) fn selectable_track(c: &ContactView) -> bool {
    !c.stale && !c.resolved_missile && !c.decoy && c.resolved_kind != Some(BodyKind::Missile)
}

impl LuminalApp {
    pub(super) fn flight_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if tac_button(
                ui,
                if self.audio.muted { "MUTED" } else { "SOUND" },
                EVec2::new(66.0, 20.0),
                pal().accent,
                !self.audio.muted,
                true,
            )
            .clicked()
            {
                self.toggle_sound();
            }
            ui.spacing_mut().slider_width = 110.0;
            if ui
                .add(egui::Slider::new(&mut self.audio.volume, 0.0..=1.0).show_value(false))
                .on_hover_text("Effects volume · default 35%")
                .changed()
            {
                self.audio.settings_changed();
            }
        });
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("MUSIC")
                    .monospace()
                    .size(10.0)
                    .color(pal().text_muted),
            );
            ui.spacing_mut().slider_width = 130.0;
            if ui
                .add(egui::Slider::new(&mut self.audio.music_volume, 0.0..=1.0).show_value(false))
                .on_hover_text(format!(
                    "{}  ·  {}\nDefault 25% · slide to zero to disable",
                    self.theme.name(),
                    self.theme.music_title()
                ))
                .changed()
            {
                self.audio.settings_changed();
            }
        });
        if tac_button(ui,if self.quiet_detections {"DETECTIONS QUIET"} else {"QUIET DETECTIONS"},EVec2::new(206.0,23.0),pal().accent,self.quiet_detections,true)
            .on_hover_text("Fleet bearings share one fan, and new tracks share one notice and one tone. Quiet also hides that fan, the notice, and routine beam noise. A selected track keeps its bearing. Hits, launches and losses still report.")
            .clicked() {self.quiet_detections = !self.quiet_detections;}
        if self.bloom.available() && tac_button(ui,if self.bloom.enabled {"BLOOM ON"} else {"BLOOM OFF"},EVec2::new(206.0,23.0),pal().accent,self.bloom.enabled,true)
            .on_hover_text("Bright things on the plot bleed light into what is around them. Labels and readouts are not affected. Off draws the plot exactly as before.")
            .clicked() {self.bloom.enabled = !self.bloom.enabled;}
        if tac_button(ui,if self.show_advice {"PWO ADVICE ON"} else {"PWO ADVICE OFF"},EVec2::new(206.0,23.0),pal().accent,self.show_advice,true)
            .on_hover_text("The Principal Warfare Officer's one-line suggestion at the foot of the plot, from your own picture only.")
            .clicked() {self.show_advice = !self.show_advice;}
    }
}

impl LuminalApp {
    /// The verdict stays legible over the star, flares and large fleets.
    pub(super) fn verdict(&mut self, ui: &mut egui::Ui, plot: Rect, view: &View) {
        let Some(o) = &view.outcome else {
            return;
        };
        let result = self.own_faction().map(|f| o.winner == f);
        let (title, color) = match result {
            Some(true) => ("VICTORY", FRIEND),
            Some(false) => ("DEFEAT", DANGER),
            None => ("MISSION ENDED", pal().text_hi),
        };
        let center = plot.center_top() + EVec2::new(0., (plot.height() * 0.35).clamp(117., 202.));
        let panel = Rect::from_center_size(
            center,
            EVec2::new((plot.width() - 530.).clamp(400., 610.), 200.),
        );
        let p = ui.painter_at(panel);
        chamfer(
            &p,
            panel.shrink(1.),
            12.,
            pal().panel_bg,
            Stroke::new(1., color.gamma_multiply(0.65)),
        );
        let at = |y: f32| panel.center_top() + EVec2::new(0., y);
        let mid = egui::Align2::CENTER_CENTER;
        p.text(
            at(22.),
            mid,
            format!(
                "{}   /   T+ {}",
                self.chosen_scenario.name().to_uppercase(),
                fmt_time(o.t)
            ),
            mono(12.),
            pal().text_muted,
        );
        p.text(at(54.), mid, title, egui::FontId::proportional(32.), color);
        let summary = p.layout(
            o.reason.clone(),
            egui::FontId::proportional(15.),
            pal().text_hi,
            panel.width() - 48.,
        );
        p.galley(at(90.) - summary.size() * 0.5, summary, pal().text_hi);
        let earned = self.earned.as_deref().unwrap_or_default();
        let challenge = service_record::Honour::challenge(self.chosen_scenario);
        let earned_text = earned
            .iter()
            .map(|h| h.name())
            .collect::<Vec<_>>()
            .join("  ·  ");
        if !earned.is_empty() {
            p.text(
                at(119.),
                mid,
                format!("★   {earned_text}"),
                mono(12.),
                BELIEF,
            );
        }
        if view.role == Role::Faction(ESCORT)
            && let Some(h) = challenge.filter(|h| !earned.contains(h))
        {
            let y = if earned.is_empty() { 128. } else { 138. };
            p.text(
                at(y),
                mid,
                format!("☆   {}   /   {}", h.name(), h.citation()),
                mono(11.),
                pal().text_muted,
            );
        }
        let button = Rect::from_center_size(at(169.), EVec2::new(304., 32.));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("debrief_open")
                .max_rect(button),
        );
        let mut notes = if view.rescue.is_some() {
            "Replay the flight and review each rescue.".to_owned()
        } else {
            "Replay the true paths alongside your side’s last estimates.".to_owned()
        };
        if let Role::Faction(_) = self.role
            && view.rescue.is_none()
        {
            for c in view.contacts.iter().take(5) {
                let kind = match c.last_source {
                    Source::Ping => "ping",
                    Source::Echo => "echo",
                    Source::Emission => "emission",
                };
                notes.push_str(&format!(
                    "\n{} · {} · light T+ {} · received T+ {} · {kind}",
                    contact_label(c),
                    c.detection.label(),
                    fmt_time(c.last_emitted_at),
                    fmt_time(c.last_received_at)
                ));
            }
            if view.pending_orders > 0 {
                notes.push_str(&format!(
                    "\n{} orders still in transit",
                    view.pending_orders
                ));
            }
        }
        if tac_button(
            &mut child,
            "DEBRIEF   /   REPLAY MISSION",
            button.size(),
            pal().accent,
            true,
            true,
        )
        .on_hover_text(notes)
        .clicked()
            && let Some(data) = self.session.debrief(self.role)
        {
            let mut debrief = debrief_view::DebriefState::new(data, self.own_faction());
            debrief.rescue = view.rescue;
            debrief.honours = earned.to_vec();
            self.debrief_fit = true;
            self.track_player = false;
            self.intro = Intro::Done;
            self.debrief = Some(debrief);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_watch_allows_resuming_after_a_pickup_and_respects_explicit_seeking() {
        let app = LuminalApp::new_with_scenario(
            Scenario::Lifeline,
            ShipClass::Picket,
            theme::Theme::Luminal,
        );
        let mut v = app.session.view(app.role);
        v.paused = false;
        let mut watch = Watch {
            enabled: true,
            ..Default::default()
        };
        assert!(!watch.update(&v, false));
        v.rescue.as_mut().unwrap().boats[0].rescued_at = Some(0.);
        assert!(watch.update(&v, false));
        assert_eq!(watch.reason, Some("CREW ABOARD"));
        v.paused = true;
        assert!(!watch.update(&v, false));
        assert!(watch.reason.is_some());
        v.paused = false;
        assert!(!watch.update(&v, false));
        assert!(watch.reason.is_none());
        v.rescue.as_mut().unwrap().boats[1].rescued_at = Some(0.);
        assert!(!watch.update(&v, true));
        assert!(!watch.update(&v, false));
    }
    #[test]
    fn mission_preview_is_reversible_and_a_key_release_cannot_take_the_helm() {
        let mut app = LuminalApp::new_with_scenario(
            Scenario::Lifeline,
            ShipClass::Picket,
            theme::Theme::Luminal,
        );
        app.rescue_order(&app.session.view(app.role), 0);
        let seed = app.seed;
        let ctx = egui::Context::default();
        let frame = |app: &mut LuminalApp, key: egui::Key, pressed: bool| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, EVec2::new(1280., 720.))),
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.frame(ui)).textures_delta.clear();
        };
        frame(&mut app, egui::Key::Escape, true);
        assert!(app.selection_pending);
        let at = app.session.view(app.role).time;
        frame(&mut app, egui::Key::Escape, false);
        frame(&mut app, egui::Key::ArrowUp, true);
        assert_ne!(app.chosen_scenario, Scenario::Lifeline);
        assert_eq!(at, app.session.view(app.role).time);
        frame(&mut app, egui::Key::Escape, true);
        assert!(!app.selection_pending);
        frame(&mut app, egui::Key::ArrowUp, false);
        assert_eq!(app.chosen_scenario, Scenario::Lifeline);
        assert_eq!(app.seed, seed);
        assert!(app.manual_flight.is_none());
        assert!(app.session.view(app.role).bodies[0].autopilot.is_some());
    }
}
