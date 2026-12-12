//! Navigation station for Lifeline. The cards, beacon clicks and number keys
//! all give the standard move-and-stop order. Only the core can board a crew.
use super::*;
use egui::Align2 as Align;
use luminal_core::world::rescue::{Rescue, Status};

fn destination(r: &Rescue, i: usize) -> Vec2 {
    r.boats.get(i).map_or(r.gate, |b| b.pos)
}

fn enabled(r: &Rescue, i: usize, time: f64) -> bool {
    r.boats.get(i).map_or(r.aboard() >= Rescue::REQUIRED, |b| {
        b.status(time) == Status::Waiting
    })
}

fn course(view: &View, ship: &BodyView) -> Option<Vec2> {
    match ship.autopilot?.order {
        Order::MoveTo { frame, offset } => Some(view.celestials.get(frame)?.pos + offset),
        _ => None,
    }
}

pub fn warp(view: &View, ship: &BodyView, rescue: &Rescue) -> f64 {
    // Give the pilot time to read the deck and choose another leg. Cover the
    // distance quickly, then let the pilot see the approach and the transfer.
    if rescue.boats.iter().any(|b| b.docking_since.is_some()) {
        return 20.0;
    }
    let Some(point) = course(view, ship) else {
        return 30.0;
    };
    let distance = (point - ship.pos).length();
    (28.0 + 220.0 * (distance / 1_000_000.0).clamp(0.0, 1.0)).min(248.0)
}

pub fn fit(view: &View, r: &Rescue, rect: Rect) -> Camera {
    let mut lo = r.gate;
    let mut hi = r.gate;
    for pos in r
        .boats
        .iter()
        .map(|b| b.pos)
        .chain(view.bodies.iter().map(|b| b.pos))
    {
        lo.x = lo.x.min(pos.x);
        lo.y = lo.y.min(pos.y);
        hi.x = hi.x.max(pos.x);
        hi.y = hi.y.max(pos.y);
    }
    let span = hi - lo;
    let w = (rect.width() - 180.0).max(200.0) as f64;
    let h = (rect.height() - 204.0).max(140.0) as f64;
    let km_per_px = (span.x / w).max(span.y / h) * 1.08;
    Camera {
        center: (hi + lo) * 0.5,
        km_per_px,
    }
}

pub fn at(rescue: &Rescue, cam: &Camera, rect: Rect, pos: Pos2, time: f64) -> Option<usize> {
    let range = (Rescue::RADIUS / cam.km_per_px) as f32;
    (0..=3)
        .filter(|&i| enabled(rescue, i, time))
        .find(|&i| to_screen(cam, rect, destination(rescue, i)).distance(pos) <= range.max(32.0))
}

pub fn advice(r: &Rescue, ship: &BodyView, view: &View) -> advice::Advice {
    let (text, urgent) = if let Some(boat) = r.boats.iter().find(|b| b.docking_since.is_some()) {
        (
            format!(
                "Transferring {} crew. Hold position for {} more seconds.",
                boat.name,
                (Rescue::TRANSFER - view.time + boat.docking_since.unwrap())
                    .ceil()
                    .max(0.0)
            ),
            false,
        )
    } else if r.aboard() >= Rescue::REQUIRED {
        if r.boats
            .iter()
            .all(|b| b.status(view.time) != Status::Waiting)
        {
            (
                "All surviving crews aboard. Select the gate [4] to extract.".into(),
                true,
            )
        } else {
            (
                "We can leave now [4]. Check the gate clock before going back for the last crew."
                    .into(),
                true,
            )
        }
    } else if course(view, ship).is_some_and(|point| {
        r.boats.iter().any(|b| {
            b.status(view.time) == Status::Waiting && (b.pos - point).length() < Rescue::RADIUS
        })
    }) {
        (
            format!(
                "Helm will brake to dock. Stay below {:.0} km/s for {:.0} seconds. A fast pass resets the transfer.",
                Rescue::MAX_SPEED,
                Rescue::TRANSFER
            ),
            false,
        )
    } else {
        ("Select a lifeboat on the left or click its beacon. Watch the air clocks. Space pauses while you plan.".into(),false)
    };
    advice::Advice { text, urgent }
}

fn arc(p: &egui::Painter, at: Pos2, radius: f32, from: f32, frac: f32, width: f32, color: Color32) {
    if frac < 0.001 || radius > 6000.0 {
        return;
    }
    let points = (0..=64)
        .map(|k| at + EVec2::angled(from + std::f32::consts::TAU * frac * k as f32 / 64.0) * radius)
        .collect();
    p.add(Shape::line(points, Stroke::new(width, color)));
}

/// Concentric rings show physical pickup range and, in the small marker,
/// air remaining. On the replay the status is the one at the playhead.
pub fn beacons(
    p: &egui::Painter,
    cam: &Camera,
    rect: Rect,
    r: &Rescue,
    time: f64,
    wall: f64,
    replay: bool,
) {
    let radius = (Rescue::RADIUS / cam.km_per_px) as f32;
    let survived = r
        .boats
        .iter()
        .filter(|b| b.status(time) == Status::Aboard)
        .count();
    for i in 0..=3 {
        let center = to_screen(cam, rect, destination(r, i));
        if !rect.expand(radius.max(90.0)).contains(center) {
            continue;
        }
        let boat = r.boats.get(i);
        let status = boat.map_or(Status::Waiting, |b| b.status(time));
        let gate = boat.is_none();
        let name = boat.map_or("Gate", |b| b.name);
        let until = boat.map_or(Rescue::CLOSES, |b| b.air_until);
        let left = until - time;
        let docking = if replay {
            None
        } else {
            boat.and_then(|b| b.docking_since)
        };
        let tone = match status {
            Status::Aboard => FRIEND,
            Status::Lost => pal().text_muted,
            Status::Waiting if gate && survived < Rescue::REQUIRED => ARMOUR,
            Status::Waiting if docking.is_some() => FRIEND,
            Status::Waiting if left < 900.0 => SYS_DAMAGED,
            Status::Waiting if gate => pal().accent,
            Status::Waiting => BELIEF,
        };
        let active = status == Status::Waiting;
        if active && (19.0..6000.0).contains(&radius) {
            p.circle_stroke(center, radius, Stroke::new(1.0, tone.gamma_multiply(0.52)));
        }
        let phase = (wall as f32 * 0.55 + i as f32 * 0.25).fract();
        if active {
            fx::glow(p, center, 50.0, tone, 0.14);
            fx::wavefront(
                p,
                center,
                19.0 + phase * 26.0,
                7.0,
                tone,
                0.32 * (1.0 - phase),
            );
            let fraction = docking.map_or(left / until, |since| (time - since) / Rescue::TRANSFER);
            p.circle_stroke(center, 18.0, Stroke::new(2.0, tone.gamma_multiply(0.2)));
            arc(
                p,
                center,
                18.0,
                -std::f32::consts::FRAC_PI_2,
                fraction.clamp(0., 1.) as f32,
                2.0,
                tone,
            );
        }
        if gate {
            for j in 0..3 {
                let angle = wall as f32 * 0.25 + j as f32 * std::f32::consts::TAU / 3.0;
                arc(p, center, 26.0, angle, 0.225, 3.0, tone);
                p.circle_filled(center + EVec2::angled(angle) * 26.0, 2.8, WHITE);
            }
            fx::glow(p, center, 19.0, tone, 0.5);
        } else if status == Status::Aboard {
            p.add(Shape::line(
                vec![
                    center + EVec2::new(-7., 0.),
                    center + EVec2::new(-2., 5.),
                    center + EVec2::new(8., -6.),
                ],
                Stroke::new(2., tone),
            ));
        } else {
            let glyph = if status == Status::Lost { "×" } else { "+" };
            p.text(center, Align::CENTER_CENTER, glyph, mono(22.0), tone);
        }
        let label = match status {
            Status::Aboard => "ABOARD".into(),
            Status::Lost => "SIGNAL LOST".into(),
            Status::Waiting if gate && survived < Rescue::REQUIRED => "LOCKED".into(),
            Status::Waiting if docking.is_some() => "DOCKING".into(),
            Status::Waiting => fmt_time(left.max(0.0)),
        };
        let below = center.y < rect.center().y;
        let y = if below { 43.0 } else { -62.0 };
        p.text(
            center + EVec2::new(0., y),
            Align::CENTER_CENTER,
            format!("0{}   {}", i + 1, name.to_uppercase()),
            mono(13.0),
            tone,
        );
        p.text(
            center + EVec2::new(0., y + 18.),
            Align::CENTER_CENTER,
            label,
            mono(11.0),
            pal().text_hi,
        );
    }
}
const WHITE: Color32 = Color32::from_rgb(228, 248, 255);

impl LuminalApp {
    pub(super) fn rescue_order(&mut self, view: &View, i: usize) {
        let Some(rescue) = &view.rescue else { return };
        if i > 3 || !enabled(rescue, i, view.time) || view.outcome.is_some() {
            return;
        }
        let Some(ship) = view
            .bodies
            .iter()
            .find(|b| b.controllable && Some(b.faction) == self.own_faction())
        else {
            return;
        };
        self.manual_flight = None;
        self.command(Command::MoveTo {
            body: ship.id,
            point: destination(rescue, i),
        });
    }

    pub(super) fn rescue_deck(&mut self, ui: &mut egui::Ui, view: &View, rescue: &Rescue) {
        let Some(ship) = view.bodies.iter().find(|b| b.controllable) else {
            return;
        };
        let now = view.outcome.as_ref().map_or(view.time, |o| o.t);
        let width = ui.available_width();
        let margin = (width * 0.02).min(36.);
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let p = ui.painter_at(rect);
        let x = rect.left() + margin;
        let title = Pos2::new(x, rect.top() + 18.0);
        let accent = pal().accent;
        let name = format!("{}   /   RESCUE CONTROL", ship.name.to_uppercase());
        p.text(title, Align::LEFT_CENTER, name, mono(14.), accent);
        let readout = format!(
            "{}    ·    {:.0} g    ·    HEAT {:.0}%    ·    {} CREWS ABOARD",
            fmt_speed(ship.vel.length()),
            ship.thrust.length() / G0,
            ship.thermal.heat_fraction() * 100.0,
            rescue.aboard()
        );
        p.text(
            Pos2::new(x, title.y + 21.),
            Align::LEFT_CENTER,
            readout,
            mono(11.),
            pal().text_hi,
        );
        let tile_w = width - 2.0 * margin;
        let height = (rect.height() - 89.) / 4.;
        for i in 0..=3 {
            let card = Rect::from_min_size(
                Pos2::new(x, rect.top() + 55. + i as f32 * (height + 8.)),
                EVec2::new(tile_w, height),
            );
            let boat = rescue.boats.get(i);
            let point = destination(rescue, i);
            let time = boat.map_or(Rescue::CLOSES, |b| b.air_until);
            let ready = enabled(rescue, i, now) && view.outcome.is_none();
            let on_course =
                course(view, ship).is_some_and(|end| (end - point).length() < Rescue::RADIUS);
            let resp = ui.interact(
                card,
                ui.id().with(("lifeboat", i)),
                if ready {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let active = ready && (on_course || resp.hovered());
            let status = boat.map_or(Status::Waiting, |b| b.status(now));
            let color = match status {
                Status::Aboard => FRIEND,
                Status::Lost => pal().text_muted,
                Status::Waiting if time - now < 900. => SYS_DAMAGED,
                Status::Waiting if i == 3 || active => accent,
                Status::Waiting => BELIEF,
            };
            let fill = if active {
                fx::mix(pal().panel_bg, color, 0.1)
            } else {
                pal().card_bg
            };
            chamfer(
                &p,
                card,
                8.,
                fill,
                Stroke::new(1., if active { color } else { pal().edge }),
            );
            let pad = if tile_w < 270.0 { 10.0 } else { 16.0 };
            let at = |y| card.left_top() + EVec2::new(pad, y * height / 128.);
            let name = boat.map_or("Rescue gate", |b| b.name).to_uppercase();
            let font = (tile_w * 0.061).clamp(11.0, 16.0);
            p.text(
                at(24.),
                Align::LEFT_CENTER,
                format!("[{}]  {name}", i + 1),
                mono(font),
                color,
            );
            let label = match status {
                Status::Aboard => "ABOARD".into(),
                Status::Lost => "LOST".into(),
                Status::Waiting => fmt_time((time - now).max(0.)),
            };
            p.text(
                card.right_top() + EVec2::new(-pad, 24. * height / 128.),
                Align::RIGHT_CENTER,
                label,
                mono(font),
                color,
            );
            let bar = Rect::from_min_size(at(47.), EVec2::new(tile_w - pad * 2., 3.));
            p.rect_filled(bar, 1., pal().edge);
            let fraction = if status == Status::Aboard {
                1.0
            } else {
                ((time - now) / time).clamp(0., 1.) as f32
            };
            p.rect_filled(
                Rect::from_min_size(bar.min, EVec2::new(bar.width() * fraction, 3.)),
                1.,
                color,
            );
            let gap = (ship.pos - point).length();
            let start = boat.and_then(|b| b.docking_since);
            let mut line = match (boat, status, &view.outcome) {
                (None, _, Some(o)) if o.winner == ESCORT => "Extraction complete".into(),
                (None, _, Some(_)) => "Extraction failed".into(),
                (None, _, None) => "Two crews required".into(),
                (_, Status::Lost, _) => "Life support expired".into(),
                _ => "Left behind".into(),
            };
            if let Some(when) = boat.and_then(|b| b.rescued_at) {
                line = format!("Rescued at T+ {}", fmt_time(when));
            }
            if ready {
                let approach = luminal_core::autopilot::move_to(
                    State {
                        pos: ship.pos,
                        vel: ship.vel,
                    },
                    State {
                        pos: point,
                        vel: Vec2::ZERO,
                    },
                    Vec2::ZERO,
                    ship.navigation_accel,
                );
                line = if ship.navigation_accel > 0. {
                    format!("{}   /   ETA ~{}", fmt_distance(gap), fmt_age(approach.eta))
                } else {
                    format!("{}   /   DRIVE OFFLINE", fmt_distance(gap))
                };
                if let Some(at) = start {
                    line = format!("Transfer in {:.0} s", (Rescue::TRANSFER - now + at).ceil());
                }
            }
            p.text(
                at(74.),
                Align::LEFT_CENTER,
                line,
                mono(font * 0.86),
                pal().text,
            );
            let action = if ready && start.is_some() {
                "DOCKING"
            } else if on_course && ready {
                "ON COURSE"
            } else if !ready {
                ""
            } else if i == 3 {
                "EXTRACT   →"
            } else {
                "SET COURSE   →"
            };
            p.text(
                at(103.),
                Align::LEFT_CENTER,
                action,
                mono(font * 0.9),
                color,
            );
            if ready {
                if resp.clicked() {
                    self.rescue_order(view, i);
                }
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Order helm to fly here and stop. ETA is an estimate based on current drive power. Heat and course changes affect it.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use service_record::Honour;

    #[test]
    fn next_event_can_fly_the_entire_rescue_for_each_fleet() {
        for theme in theme::Theme::ALL {
            let mut app =
                LuminalApp::new_with_scenario(Scenario::Lifeline, ShipClass::Picket, theme);
            app.session.set_watch(Some(ESCORT));
            let original = app.session.view(app.role).rescue.unwrap();
            assert!(app.session.view(Role::Faction(RAIDER)).rescue.is_none());
            app.rescue_order(&app.session.view(app.role), 3);
            assert!(app.session.view(app.role).bodies[0].autopilot.is_none());
            for i in 0..4 {
                app.rescue_order(&app.session.view(app.role), i);
                app.next_event();
                app.session.tick(2.);
                let v = app.session.view(app.role);
                assert!(v.paused && !app.session.waiting_for_event());
                assert_eq!(
                    v.rescue.unwrap().aboard(),
                    (i + 1).min(3),
                    "{} leg {i} t={} {:?}",
                    theme.name(),
                    v.time,
                    v.notices
                );
            }
            let v = app.session.view(app.role);
            assert_eq!(v.outcome.as_ref().unwrap().winner, ESCORT);
            app.record_outcome(&v);
            app.record_outcome(&v);
            assert_eq!(app.earned, Some(vec![Honour::AllHands]));
            assert_eq!(app.record.summary("lifeline").unwrap().played, 1);
            app.start_seed(app.seed);
            let reset = app.session.view(app.role);
            assert_eq!(reset.rescue.unwrap(), original);
            assert_eq!(reset.time, 0.);
            assert!(app.earned.is_none());
        }
    }

    #[test]
    fn overview_keeps_the_boats_outside_the_instruments() {
        for seed in [42, 78, 102] {
            let app = LuminalApp::seeded(
                Scenario::Lifeline,
                ShipClass::Picket,
                theme::Theme::Luminal,
                seed,
                audio::Audio::default(),
            );
            let v = app.session.view(app.role);
            let r = v.rescue.unwrap();
            for (w, h) in [(640., 640.), (720., 720.), (900., 900.)] {
                let rect = Rect::from_min_size(Pos2::ZERO, EVec2::new(w, h));
                let cam = fit(&v, &r, rect);
                for point in r
                    .boats
                    .map(|b| b.pos)
                    .into_iter()
                    .chain([r.gate, v.bodies[0].pos])
                {
                    let p = to_screen(&cam, rect, point);
                    assert!(
                        p.x >= 88. && p.y >= 88. && p.y <= rect.bottom() - 90. && p.x < w - 68.,
                        "{p:?} in {rect:?}"
                    );
                }
            }
        }
    }
}
