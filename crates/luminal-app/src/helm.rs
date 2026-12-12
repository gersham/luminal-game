//! Selection prepares a destination. Only an explicit helm order changes
//! the course. A map order never changes the inspected sensor contact.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MovementMode {
    Alongside,
    Intercept,
    Flyby,
    Standoff,
    Close,
}

impl MovementMode {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Alongside => "ALONGSIDE",
            Self::Intercept => "INTERCEPT",
            Self::Flyby => "FLYBY",
            Self::Standoff => "STANDOFF",
            Self::Close => "CLOSE",
        }
    }
    pub(super) fn help(self) -> &'static str {
        match self {
            Self::Alongside => "Match one light-second alongside. When escorting, screen threats.",
            Self::Intercept => {
                "Approach a bearing, then match velocity and hold 1,000 km away once located."
            }
            Self::Flyby => "Fly through at speed, then coast after the pass.",
            Self::Standoff => {
                "Stay outside short-range missile range, or beam range when out of LRMs."
            }
            Self::Close => "Brake into beam range and match motion.",
        }
    }
    fn command(self, body: BodyId, target: InterceptTarget) -> Command {
        match self {
            Self::Alongside => Command::Alongside { body, target },
            Self::Intercept => Command::Intercept { body, target },
            Self::Flyby => Command::Flyby { body, target },
            Self::Standoff | Self::Close => Command::CombatRange {
                body,
                target,
                standoff: self == Self::Standoff,
            },
        }
    }
    pub(super) fn of(order: Order) -> Option<Self> {
        match order {
            Order::Follow { .. } | Order::Alongside { .. } => Some(Self::Alongside),
            Order::Intercept(_) => Some(Self::Intercept),
            Order::Flyby(_) => Some(Self::Flyby),
            Order::CombatRange(_, true) => Some(Self::Standoff),
            Order::CombatRange(_, false) => Some(Self::Close),
            _ => None,
        }
    }
    pub(super) fn key(key: egui::Key) -> Option<Self> {
        use egui::Key;
        Some(match key {
            Key::Num0 => Self::Alongside,
            Key::Num1 => Self::Close,
            Key::Num2 => Self::Standoff,
            Key::Num3 => Self::Flyby,
            Key::Num4 | Key::I => Self::Intercept,
            _ => return None,
        })
    }
    pub(super) fn check(
        self,
        view: &View,
        ship: &BodyView,
        target: Option<InterceptTarget>,
    ) -> Result<InterceptTarget, &'static str> {
        if ship.jump.is_some() {
            return Err("Jump in progress");
        }
        if ship.damage.operating_effectiveness(System::Propulsion) <= 0. {
            return Err("Drive offline");
        }
        match target {
            None => Err("Select a ship or press C to cycle contacts"),
            Some(t @ InterceptTarget::Own(id))
                if id != ship.id
                    && view.bodies.iter().any(|b| {
                        b.id == id && b.faction == ship.faction && b.kind != BodyKind::Missile
                    }) =>
            {
                Ok(t)
            }
            Some(t @ InterceptTarget::Contact(id)) => {
                let Some(c) = view.contacts.iter().find(|c| {
                    c.id == id && !c.stale && c.detection >= sensors::DetectionLevel::Bearing
                }) else {
                    return Err("Track lost. Select a live contact.");
                };
                if c.resolved_missile || c.decoy {
                    return Err("Select a ship or station");
                }
                if c.track.is_none() && self != Self::Intercept {
                    return Err("Bearing only. Use Intercept [I] or ping [P] for range.");
                }
                Ok(t)
            }
            _ => Err("Select another ship"),
        }
    }
}

pub(super) fn movement_target(order: Order) -> Option<InterceptTarget> {
    match order {
        Order::Follow { target, .. } => Some(InterceptTarget::Own(target)),
        Order::Alongside { target, .. } => Some(InterceptTarget::Contact(target)),
        Order::Intercept(t)
        | Order::Flyby(t)
        | Order::KeepRange(t, _)
        | Order::CombatRange(t, _)
        | Order::Evade(t) => Some(t),
        _ => None,
    }
}

impl LuminalApp {
    /// A deliberate selection wins over an earlier movement order. Automatic
    /// acquisition alone must never send an existing formation somewhere else.
    pub(super) fn helm_target(&self, ship: &BodyView) -> Option<InterceptTarget> {
        self.helm_mark
            .or_else(|| match self.inspected {
                Some(Selection::Contact(c)) => Some(InterceptTarget::Contact(c)),
                Some(Selection::Body(id)) if ship.id != id => Some(InterceptTarget::Own(id)),
                _ => None,
            })
            .or_else(|| ship.autopilot.and_then(|a| movement_target(a.order)))
    }

    pub(super) fn order_helm(
        &mut self,
        view: &View,
        ship: &BodyView,
        mode: MovementMode,
        target: Option<InterceptTarget>,
    ) {
        match mode.check(view, ship, target) {
            Ok(t) => {
                self.command(mode.command(ship.id, t));
                if self.last_message.is_none() {
                    self.helm_mark = Some(t);
                    self.movement_mode = mode;
                }
            }
            Err(why) => {
                self.tactical_log.push(
                    "helm_unavailable".into(),
                    why.to_uppercase(),
                    pal().warm,
                    view.time,
                );
                self.last_message = Some(why.into());
                self.audio.play(audio::Cue::Alert);
            }
        }
    }

    pub(super) fn move_to_ship(&mut self, view: &View, ship: &BodyView, target: InterceptTarget) {
        let mode = if matches!(target, InterceptTarget::Own(_)) {
            MovementMode::Alongside
        } else {
            ship.autopilot
                .and_then(|a| MovementMode::of(a.order))
                .unwrap_or(self.movement_mode)
        };
        self.order_helm(view, ship, mode, Some(target));
    }
}

/// Right-click uses the nearest marker, as left-click and hover do. A distant
/// friendly in the same pick radius must not steal a more precise contact hit.
pub(super) fn hit(
    view: &View,
    ship: &BodyView,
    cam: &Camera,
    rect: Rect,
    at: Pos2,
) -> Option<InterceptTarget> {
    let own = view
        .bodies
        .iter()
        .filter(|b| b.id != ship.id && b.faction == ship.faction && b.kind != BodyKind::Missile)
        .map(|b| (InterceptTarget::Own(b.id), b.pos));
    let contacts = view.contacts.iter().filter_map(|c| {
        c.track
            .as_ref()
            .map(|t| (InterceptTarget::Contact(c.id), t.pos))
    });
    own.chain(contacts)
        .map(|(t, pos)| (t, to_screen(cam, rect, pos).distance(at)))
        .filter(|(_, d)| *d < 14.)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, PointerButton};

    fn frame(app: &mut LuminalApp, ctx: &egui::Context, events: Vec<Event>) -> egui::FullOutput {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, EVec2::new(1280., 720.))),
                events,
                ..Default::default()
            },
            |ui| app.frame(ui),
        );
        out.textures_delta.clear();
        out
    }

    fn click(app: &mut LuminalApp, ctx: &egui::Context, button: PointerButton, pos: Pos2) {
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }

    fn press(app: &mut LuminalApp, ctx: &egui::Context, key: Key) {
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                }],
            );
        }
    }

    fn order(app: &LuminalApp) -> Option<Order> {
        app.session
            .view(app.role)
            .bodies
            .iter()
            .find(|b| b.controllable)
            .unwrap()
            .autopilot
            .map(|a| a.order)
    }

    fn relief() -> LuminalApp {
        let mut app = LuminalApp::new_with_scenario(
            Scenario::Relief,
            ShipClass::Cruiser,
            theme::Theme::Luminal,
        );
        app.session.set_watch(Some(ESCORT));
        app.command(Command::SetPaused(false));
        app.session.tick(1300. / app.session.view(app.role).warp);
        app.command(Command::SetPaused(true));
        app.opening_fit = false;
        app
    }

    #[test]
    fn resizing_gives_extra_width_to_the_plot_and_keeps_both_command_rows_in_view() {
        use deck::Icon;
        for scenario in [Scenario::Relief, Scenario::Lifeline] {
            let mut app =
                LuminalApp::new_with_scenario(scenario, ShipClass::Cruiser, theme::Theme::Luminal);
            let ctx = egui::Context::default();
            for replay in [false, true] {
                if replay {
                    let data = app.session.debrief(Role::Spectator).unwrap();
                    app.debrief = Some(debrief_view::DebriefState::new(data, app.own_faction()));
                }
                for (w, h) in [
                    (1440., 900.),
                    (1920., 900.),
                    (1920., 1080.),
                    (1366., 768.),
                    (1280., 720.),
                    (2560., 720.),
                    (1024., 600.),
                    (800., 600.),
                    (800., 800.),
                    (2560., 2880.),
                    (640., 360.),
                    (600., 330.),
                    (2880., 1800.),
                    (5120., 2160.),
                    (3440., 1440.),
                ] {
                    let scale = deck::scale(EVec2::new(w, h));
                    let mut input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            EVec2::new(w, h) / scale,
                        )),
                        ..Default::default()
                    };
                    input
                        .viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(scale);
                    // Hold the new size for another pass to catch rounding
                    // that would otherwise keep changing zoom on a static window.
                    ctx.run_ui(input.clone(), |ui| app.frame(ui))
                        .textures_delta
                        .clear();
                    let previous = app.map_size;
                    // Read current widget bounds during the pass. After run_ui
                    // egui swaps the current and previous hit-test buffers.
                    let mut output = ctx.run_ui(input, |ui| {
                        app.frame(ui);
                        if !replay && scenario != Scenario::Lifeline {
                            let split = w - app.map_size.x * scale;
                            for icon in [
                                Icon::Run,
                                Icon::Next,
                                Icon::Intercept,
                                Icon::Flyby,
                                Icon::Alongside,
                                Icon::Standoff,
                                Icon::Close,
                                Icon::Coast,
                                Icon::Stop,
                                Icon::Silent,
                                Icon::Ping,
                                Icon::Decoy,
                                Icon::Jump,
                                Icon::Long,
                                Icon::Short,
                                Icon::Auto,
                                Icon::Direct,
                                Icon::Aim,
                                Icon::Hold,
                            ] {
                                let hit = ctx
                                    .read_response(icon.id())
                                    .unwrap_or_else(|| panic!("missing {icon:?}"));
                                let r = hit.rect;
                                assert!(
                                    hit.interact_rect.contains_rect(r.shrink(1.))
                                        && r.top() >= 0.
                                        && r.bottom() * scale <= h + 0.51
                                        && r.right() * scale <= split + 0.51,
                                    "{icon:?} at {w}×{h} split {split}: {r:?}, clipped to {:?}",
                                    hit.interact_rect
                                );
                            }
                        }
                    });
                    output.textures_delta.clear();
                    let width = app.map_size.x * scale;
                    let height = app.map_size.y * scale;
                    let split = w - width;
                    assert_eq!(previous, app.map_size, "zoom drift at {w}×{h}");
                    assert!(
                        height >= 0.7 * h - 0.1 && height <= h + 0.51,
                        "{w}×{h}: {height}"
                    );
                    if w / h >= 1.6 {
                        // The 1440×900 deck is 540 pixels wide. A wider
                        // window at the same height must keep that boundary.
                        assert!((split - 0.6 * h).abs() <= 0.51, "{w}×{h}: {split}");
                        assert!((height - h).abs() <= 0.51);
                    } else if w >= h {
                        assert!((width - height).abs() <= 0.51, "{w}×{h}");
                    }
                    let labels: &[&str] = if replay {
                        &["LIVE PLOT"]
                    } else if scenario == Scenario::Lifeline {
                        &["[1]  KITE", "[4]  RESCUE GATE"]
                    } else {
                        &["HELM", "FIRE CONTROL", "LRM", "SRM   ·   FLECHETTE BUS"]
                    };
                    for &label in labels {
                        assert!(
                            output.shapes.iter().any(|s| {
                                let Shape::Text(t) = &s.shape else {
                                    return false;
                                };
                                let r = Rect::from_min_size(t.pos, t.galley.size());
                                t.galley.text() == label
                                    && r.top() >= 0.
                                    && r.right() * scale <= split + 0.51
                                    && r.bottom() * scale <= h
                                    && s.clip_rect.contains_rect(r.shrink(1.))
                            }),
                            "{w}×{h}: {label} is clipped or missing"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn long_ship_and_class_names_fit_above_the_readouts() {
        let mut app = LuminalApp::new_with_scenario(
            Scenario::Relief,
            ShipClass::Cruiser,
            theme::Theme::Culture,
        );
        let view = app.session.view(app.role);
        let ship = view.bodies.iter().find(|b| b.controllable).unwrap();
        let output = frame(&mut app, &egui::Context::default(), vec![]);
        let bounds = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| {
                    let Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    let r = Rect::from_min_size(t.pos, t.galley.size());
                    (t.galley.text() == label
                        && r.right() <= 432.
                        && s.clip_rect.contains_rect(r.shrink(1.)))
                    .then_some(r)
                })
                .unwrap_or_else(|| panic!("clipped or missing {label}"))
        };
        let name = bounds(&ship.name);
        let class = bounds(ship.display_class.as_deref().unwrap());
        let hull = bounds("Hull");
        assert!(
            name.bottom() <= class.top() && class.bottom() < hull.top(),
            "name {name:?}, class {class:?}, hull {hull:?}"
        );
    }

    #[test]
    fn widened_plot_accepts_orders_up_to_the_deck_edge() {
        let mut app = relief();
        let ctx = egui::Context::default();
        frame(&mut app, &ctx, vec![]);
        app.track_player = false;
        app.intro = Intro::Done;
        app.camera.km_per_px = 1000.;
        // At 1280×720 this strip used to belong to the controls.
        let click_at = Pos2::new(492., 330.);
        let plot = Rect::from_min_max(Pos2::new(432., 0.), Pos2::new(1280., 720.));
        let point = to_world(&app.camera, plot, click_at);
        click(&mut app, &ctx, PointerButton::Secondary, click_at);
        let Some(Order::MoveTo { frame, offset }) = order(&app) else {
            panic!("expected a course to the clicked point");
        };
        let dest = app.session.view(app.role).celestials[frame].pos + offset;
        assert!((dest - point).length() < 0.01);
    }

    fn press_icon(app: &mut LuminalApp, ctx: &egui::Context, icon: deck::Icon) {
        frame(app, ctx, vec![]);
        let pos = ctx
            .read_response(icon.id())
            .unwrap_or_else(|| panic!("{icon:?}"))
            .rect
            .center();
        click(app, ctx, PointerButton::Primary, pos);
    }

    #[test]
    fn silent_running_stays_on_the_helm_and_ping_breaks_it() {
        let mut app = relief();
        let ctx = egui::Context::default();
        let own = |a: &LuminalApp| a.session.view(a.role).bodies.into_iter().find(|b| b.controllable).unwrap();
        app.station = deck::Station::Log;
        press_icon(&mut app, &ctx, deck::Icon::Silent);
        assert!(own(&app).controls.emcon.is_some());
        assert_eq!(own(&app).thrust, Vec2::ZERO);
        press(&mut app, &ctx, Key::Q);
        assert!(own(&app).controls.emcon.is_none());
        press(&mut app, &ctx, Key::Q);
        press_icon(&mut app, &ctx, deck::Icon::Ping);
        assert!(own(&app).controls.emcon.is_none());
        assert_eq!(own(&app).emissivity.ping, 1.);
    }

    #[test]
    fn helm_and_fire_stay_live_across_stations_and_cancel_refunds_the_queue() {
        use deck::{Icon, Station};
        let mut app = relief();
        let ctx = egui::Context::default();
        let ship = |a: &LuminalApp| {
            a.session
                .view(a.role)
                .bodies
                .into_iter()
                .find(|b| b.controllable)
                .unwrap()
        };
        let view = app.session.view(app.role);
        let c = view
            .contacts
            .iter()
            .find(|c| !c.stale && c.track.is_some() && !c.resolved_missile)
            .unwrap()
            .id;
        app.select_object(Selection::Contact(c), &view);
        let start = ship(&app);
        let bank = Payload::Nuclear.index();
        let salvo = start.ship_class.unwrap().launchers(Payload::Nuclear);
        for station in [
            Station::Overview,
            Station::Systems,
            Station::Fleet,
            Station::Settings,
            Station::Log,
            Station::Contact,
        ] {
            app.station = station;
            press_icon(&mut app, &ctx, Icon::Flyby);
            assert_eq!(order(&app), Some(Order::Flyby(InterceptTarget::Contact(c))));
            press_icon(&mut app, &ctx, Icon::Intercept);
            assert_eq!(
                order(&app),
                Some(Order::Intercept(InterceptTarget::Contact(c)))
            );
            press_icon(&mut app, &ctx, Icon::Long);
            if station == Station::Overview {
                assert_eq!(ship(&app).magazine[bank], start.magazine[bank] - salvo);
                press_icon(&mut app, &ctx, Icon::Long);
            }
            assert_eq!(ship(&app).missile_queued[bank], salvo, "{station:?}");
            press_icon(&mut app, &ctx, Icon::Cancel);
            assert_eq!(ship(&app).missile_queued[bank], 0);
            assert_eq!(ship(&app).magazine[bank], start.magazine[bank] - salvo);
            assert_eq!(app.station, station);
        }
    }

    #[test]
    fn chart_toolbar_does_not_order_a_jump_or_select_underlying_markers() {
        use deck::Icon;
        let mut app = relief();
        let ctx = egui::Context::default();
        // Acquire the first resolved contact before saving the designation.
        frame(&mut app, &ctx, vec![]);
        let selected = app.inspected;
        let ship = app
            .session
            .view(app.role)
            .bodies
            .into_iter()
            .find(|b| b.controllable)
            .unwrap();
        app.jump_select = Some(ship.id);
        let camera = app.camera;
        app.fit_pending = false;
        app.track_player = false;
        app.intro = Intro::Done;
        press_icon(&mut app, &ctx, Icon::In);
        assert!(app.camera.km_per_px < camera.km_per_px);
        assert_eq!(app.jump_select, Some(ship.id));
        assert!(app.inspected == selected);
        app.jump_select = None;
        press_icon(&mut app, &ctx, Icon::Track);
        assert!(app.track_player);
        press_icon(&mut app, &ctx, Icon::Fit);
        frame(&mut app, &ctx, vec![]);
        assert!(!app.track_player);
    }

    #[test]
    fn deck_and_keys_change_the_explicit_targets_course_even_after_coast() {
        let mut app = relief();
        let ctx = egui::Context::default();
        let view = app.session.view(app.role);
        let ids: Vec<_> = view
            .contacts
            .iter()
            .filter(|c| c.track.is_some() && !c.stale)
            .map(|c| c.id)
            .collect();
        assert!(ids.len() >= 2);
        let a = InterceptTarget::Contact(ids[0]);
        let b = InterceptTarget::Contact(ids[1]);
        app.select_object(Selection::Contact(ids[0]), &view);
        frame(&mut app, &ctx, vec![]);
        press_icon(&mut app, &ctx, deck::Icon::Intercept);
        assert_eq!(order(&app), Some(Order::Intercept(a)));
        press(&mut app, &ctx, Key::C);
        assert!(app.inspected == Some(Selection::Contact(ids[1])));
        assert_eq!(
            order(&app),
            Some(Order::Intercept(a)),
            "selection alone must not steer"
        );
        press_icon(&mut app, &ctx, deck::Icon::Flyby);
        assert_eq!(order(&app), Some(Order::Flyby(b)));
        press_icon(&mut app, &ctx, deck::Icon::Coast);
        assert_eq!(order(&app), None);
        for (key, expected) in [
            (Key::Num1, Order::CombatRange(b, false)),
            (Key::Num2, Order::CombatRange(b, true)),
            (Key::Num3, Order::Flyby(b)),
            (Key::I, Order::Intercept(b)),
        ] {
            press(&mut app, &ctx, key);
            assert_eq!(order(&app), Some(expected), "{key:?}");
        }
        press(&mut app, &ctx, Key::Num0);
        assert!(matches!(order(&app),Some(Order::Alongside{target,..}) if target==ids[1]));
        assert!(app.inspected == Some(Selection::Contact(ids[1])));
        let ship = view.bodies.iter().find(|b| b.controllable).unwrap();
        app.move_to_ship(&view, ship, a);
        press(&mut app, &ctx, Key::Num4);
        assert_eq!(order(&app), Some(Order::Intercept(a)));
        assert!(
            app.inspected == Some(Selection::Contact(ids[1])),
            "map orders leave the weapon designation alone"
        );
    }

    #[test]
    fn bearing_allows_intercept_but_range_orders_do_not_replace_it_or_switch_to_a_friendly() {
        let mut app = LuminalApp::new_with_class(ShipClass::Destroyer);
        let ctx = egui::Context::default();
        app.command(Command::SetPaused(true));
        let mut v = app.session.view(app.role);
        let c = v.contacts.first().unwrap();
        assert!(c.track.is_none() && !c.stale);
        let id = c.id;
        let target = InterceptTarget::Contact(id);
        app.select_object(Selection::Contact(id), &v);
        assert!(matches!(order(&app), Some(Order::Follow { .. })));
        press(&mut app, &ctx, Key::I);
        assert_eq!(order(&app), Some(Order::Intercept(target)));
        for key in [Key::Num0, Key::Num1, Key::Num2, Key::Num3] {
            press(&mut app, &ctx, key);
            assert_eq!(order(&app), Some(Order::Intercept(target)));
            assert!(
                app.last_message
                    .as_deref()
                    .is_some_and(|m| m.contains("Bearing only"))
            );
        }
        v.contacts[0].stale = true;
        let ship = v.bodies.iter().find(|b| b.controllable).unwrap();
        assert!(
            MovementMode::Intercept
                .check(&v, ship, Some(target))
                .is_err()
        );
        assert!(
            MovementMode::Flyby
                .check(&v, ship, Some(InterceptTarget::Own(ship.id)))
                .is_err()
        );
    }

    #[test]
    fn overlapping_ship_markers_select_the_nearest_for_a_map_order() {
        let app = relief();
        let mut v = app.session.view(app.role);
        let own = v.bodies.iter().find(|b| b.controllable).unwrap().clone();
        let friend = v
            .bodies
            .iter_mut()
            .find(|b| !b.controllable && b.kind == BodyKind::Ship)
            .unwrap();
        let ally = friend.id;
        let cam = Camera {
            center: friend.pos,
            km_per_px: 1000.,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, EVec2::new(1000., 800.));
        let contact = v.contacts.iter_mut().find(|c| c.track.is_some()).unwrap();
        contact.track.as_mut().unwrap().pos = cam.center + Vec2::new(9000., 0.);
        let id = contact.id;
        assert_eq!(
            hit(&v, &own, &cam, rect, rect.center()),
            Some(InterceptTarget::Own(ally))
        );
        assert_eq!(
            hit(&v, &own, &cam, rect, rect.center() + EVec2::new(9., 0.)),
            Some(InterceptTarget::Contact(id))
        );
    }
}
