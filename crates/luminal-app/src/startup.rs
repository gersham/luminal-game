//! Mission selection is a preview. The session, including an in-flight order,
//! stays put until the pilot deploys or retries.
use super::*;
use egui::{Align2 as Align, FontId};
use service_record::Honour;

const WHITE: Color32 = Color32::from_rgb(239, 247, 255);
const MIST: Color32 = Color32::from_rgb(164, 188, 210);
const GOLD: Color32 = Color32::from_rgb(255, 200, 126);

impl theme::Theme {
    fn cover(self) -> &'static [u8] {
        match self {
            Self::Luminal => include_bytes!("../../../assets/sky/sol.png"),
            Self::GrimDark => include_bytes!("../../../assets/sky/vesper.png"),
            Self::Imperium => include_bytes!("../../../assets/sky/kestrel.png"),
            Self::Culture => include_bytes!("../../../assets/sky/quiet-reach.png"),
        }
    }
}

/// The wordmark is drawn with open crossbars, split strokes and an orbital sunrise.
fn insignia(p: &egui::Painter, origin: Pos2, unit: f32, accent: Color32) {
    const A_CENTER: f32 = (5.79 + 6.77) / 2.;
    let paths: &[&[(f32, f32)]] = &[
        &[(0., 0.), (0., 1.), (0.78, 1.)],
        &[
            (1.13, 0.),
            (1.13, 0.79),
            (1.33, 1.),
            (1.8, 1.),
            (2., 0.79),
            (2., 0.),
        ],
        &[(2.48, 1.), (2.48, 0.), (2.98, 0.58), (3.48, 0.), (3.48, 1.)],
        &[(3.99, 0.), (3.99, 1.)],
        &[(4.5, 1.), (4.5, 0.), (5.38, 1.), (5.38, 0.)],
        &[(5.79, 1.), (A_CENTER, 0.), (6.77, 1.)],
        &[(7.18, 0.), (7.18, 1.), (7.96, 1.)],
    ];
    for line in paths {
        let points = line
            .iter()
            .map(|&(x, y)| origin + EVec2::new(x, y) * unit)
            .collect();
        p.add(Shape::line(points, Stroke::new(unit * 0.082, WHITE)));
    }
    let sun = origin + EVec2::new(A_CENTER, 0.79) * unit;
    fx::glow(p, sun, unit * 0.55, accent, 0.64);
    p.circle_filled(sun, unit * 0.068, accent);
}

fn record_text(scenario: Scenario, record: Option<&service_record::Summary>) -> String {
    let mut text = scenario.forces().to_string();
    if let Some(record) = record {
        text.push_str(&format!(
            "\n\nWon {} of {} missions",
            record.won, record.played
        ));
        if let Some(t) = record.fastest_win {
            text.push_str(&format!("  ·  Best time {}", fmt_time(t)));
        }
    }
    let general = Honour::GENERAL
        .into_iter()
        .filter(|_| scenario != Scenario::Lifeline);
    for h in Honour::challenge(scenario).into_iter().chain(general) {
        let mark = if record.is_some_and(|r| r.honours.contains(&h)) {
            "★"
        } else {
            "☆"
        };
        text.push_str(&format!("\n{mark} {}  ·  {}", h.name(), h.citation()));
    }
    text
}

impl LuminalApp {
    pub(super) fn deploy_selected(&mut self) {
        if let Some(class) = self.chosen_scenario.deployed_class() {
            self.chosen_class = class;
        }
        self.restart_scenario();
        self.selection_pending = false;
        let _ = self.session.command(self.role, Command::SetPaused(false));
    }

    pub(super) fn open_missions(&mut self) {
        self.audio.menu();
        self.return_to_game = Some((self.chosen_scenario, self.theme));
        self.selection_pending = true;
    }

    fn resume(&mut self) {
        if let Some((scenario, theme)) = self.return_to_game.take() {
            self.chosen_scenario = scenario;
            self.theme = theme;
            self.selection_pending = false;
        }
    }

    pub(super) fn startup(&mut self, ui: &mut egui::Ui) -> bool {
        let bounds = ui.available_rect_before_wrap();
        let w = bounds.width();
        let h = bounds.height();
        let s = (w / 1400.0).min(h / 940.0).max(0.01);
        let tight = h < w * 0.5;
        let margin = ((w - 1650.0 * s) * 0.5).max(68.0 * s);
        let left = bounds.left() + margin;
        let right = bounds.right() - margin;
        let list_w = 435.0 * s;
        let x = left + list_w + (w * 0.061).min(130.0 * s);
        let bottom = bounds.bottom() - h * 0.085;
        let p = ui.painter_at(bounds);
        let input = |k| ui.input(|i| i.key_pressed(k));
        let index = Scenario::ALL
            .iter()
            .position(|m| *m == self.chosen_scenario)
            .unwrap_or(0);
        let stride = |i: usize, len: usize, inc: bool| {
            if inc {
                (i + 1) % len
            } else {
                (i + len - 1) % len
            }
        };
        if input(egui::Key::ArrowUp) || input(egui::Key::ArrowDown) {
            self.chosen_scenario =
                Scenario::ALL[stride(index, Scenario::ALL.len(), input(egui::Key::ArrowDown))];
            self.audio.play(audio::Cue::Click);
        }
        if input(egui::Key::ArrowLeft) || input(egui::Key::ArrowRight) {
            self.theme = theme::Theme::ALL[stride(
                self.theme as usize,
                theme::Theme::ALL.len(),
                input(egui::Key::ArrowRight),
            )];
            self.audio.play(audio::Cue::Click);
        }
        // Resolve pointer input before painting so the cover, tab and briefing
        // all show the same fleet on the frame the mouse is released.
        let y = bounds.top() + 0.092 * h;
        let tab_y = y + 109.0 * s;
        let tab_w = list_w / theme::Theme::ALL.len() as f32;
        let tabs = theme::Theme::ALL.map(|theme| {
            let i = theme as usize;
            let r = Rect::from_min_size(
                Pos2::new(left + i as f32 * tab_w, tab_y),
                EVec2::new(tab_w, 39.0 * s),
            );
            let response = ui
                .interact(r, ui.id().with(("theme", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                self.theme = theme;
                self.audio.play(audio::Cue::Click);
            }
            (theme, response)
        });
        let theme = self.theme;
        let palette = theme.palette();
        let accent = palette.accent;
        let key_art = self.title_textures[theme as usize]
            .get_or_insert_with(|| fx::texture(ui.ctx(), theme.star_name(), theme.cover()));
        p.rect_filled(bounds, 0.0, palette.background);
        // The ship occupies the right two thirds of each painting. Keep its bow
        // clear of the cards and preserve its proportions even on ultrawide screens.
        let room = bounds.right() - (left + list_w + 20.0 * s);
        let art_w = w
            .min(room / 0.67)
            .min(h * 1.1 * key_art.aspect_ratio())
            .max(1.);
        let art_h = art_w / key_art.aspect_ratio();
        let origin = bounds.right_top() - EVec2::new(art_w, 0.);
        // Fade the left edge and night side directly into this fleet's background.
        let mut cover = egui::Mesh::with_texture(key_art.id());
        for (f, alpha) in [(0., 255), (0.39, 255), (0.52, 104), (0.68, 28), (0.94, 0)] {
            let dy = f * art_h.min(h);
            let row = cover.vertices.len() as u32;
            for u in [0., 0.14, 1.] {
                cover.vertices.push(egui::epaint::Vertex {
                    pos: origin + EVec2::new(u * art_w, dy),
                    uv: Pos2::new(u, dy / art_h),
                    color: Color32::from_white_alpha(if u == 0. { 0 } else { alpha }),
                });
            }
            if row > 0 {
                for i in [row, row + 1] {
                    cover.add_triangle(i - 3, i - 2, i);
                    cover.add_triangle(i, i - 2, i + 1);
                }
            }
        }
        p.add(Shape::mesh(cover));
        insignia(&p, Pos2::new(left + 3.0 * s, y), 50.0 * s, accent);
        p.text(
            Pos2::new(left, y + 72.0 * s),
            Align::LEFT_CENTER,
            "F L E E T   C O M M A N D",
            mono(13.0 * s),
            accent,
        );
        let version = p.text(
            Pos2::new(left + 399.0 * s, y + 72.0 * s),
            Align::RIGHT_CENTER,
            BUILD_VERSION,
            mono(12.0 * s),
            MIST,
        );
        ui.interact(version, ui.id().with("version"), Sense::hover())
            .on_hover_text(build_hover());

        for (theme, response) in tabs {
            let r = response.rect;
            let active = self.theme == theme;
            let color = if active {
                theme.palette().accent
            } else if response.hovered() {
                WHITE
            } else {
                MIST
            };
            if active || response.hovered() {
                p.rect_filled(r, 0.0, color.gamma_multiply(0.12));
            }
            p.line_segment(
                [r.left_bottom(), r.right_bottom()],
                Stroke::new(
                    if active { 2.0 } else { 1.0 },
                    if active {
                        color
                    } else {
                        fx::mix(palette.background, MIST, 0.25)
                    },
                ),
            );
            p.text(
                r.center(),
                Align::CENTER_CENTER,
                theme.name(),
                FontId::proportional(16.0 * s),
                color,
            );
            response.on_hover_text(format!("{}\n{}  ·  {}\nOpposition  ·  {}\nMusic  ·  {}\n\nLRM  /  {}    SRM  /  {}\nBeam  /  {}    Jump  /  {}\nScreens  /  {}",
                theme.description(),theme.star_name(),theme.system_description(),theme.adversary(),theme.music_title(),theme.weapon(Payload::Nuclear),theme.weapon(Payload::Kinetic),theme.weapon(Payload::Beam),theme.jump(),theme.screens()));
        }

        let top = tab_y + 100.0 * s;
        let row_h = (bottom - top) / Scenario::ALL.len() as f32;
        let earned = Scenario::ALL
            .iter()
            .filter(|m| self.record.summary(m.token()).is_some_and(|r| r.won > 0))
            .count();
        p.text(
            Pos2::new(left, top - 21.0 * s),
            Align::LEFT_CENTER,
            "MISSIONS",
            mono(13.0 * s),
            MIST,
        );
        p.text(
            Pos2::new(left + list_w, top - 21.0 * s),
            Align::RIGHT_CENTER,
            format!("{earned:02} / {:02} CLEARED", Scenario::ALL.len()),
            mono(12.0 * s),
            accent,
        );
        for (i, scenario) in Scenario::ALL.into_iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(left, top + i as f32 * row_h),
                EVec2::new(list_w, row_h - 3.0 * s),
            );
            let response = ui
                .interact(r, ui.id().with(("mission", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                self.chosen_scenario = scenario;
                self.audio.play(audio::Cue::Click);
            }
            let selected = self.chosen_scenario == scenario;
            let color = if selected { accent } else { WHITE };
            let fill = if selected {
                accent.gamma_multiply(0.16)
            } else if response.hovered() {
                accent.gamma_multiply(0.09)
            } else {
                Color32::from_rgba_unmultiplied(18, 32, 51, 94)
            };
            p.rect_filled(r, 1.0, fill);
            if selected {
                p.line_segment(
                    [r.left_top(), r.left_bottom()],
                    Stroke::new(3.0 * s, accent),
                );
                p.rect_stroke(
                    r,
                    1.0,
                    Stroke::new(1.0, accent.gamma_multiply(0.45)),
                    StrokeKind::Inside,
                );
            }
            p.text(
                r.left_center() + EVec2::new(19.0, -11.0) * s,
                Align::LEFT_CENTER,
                format!("{:02}  {}", i + 1, scenario.name().to_uppercase()),
                mono(16.0 * s),
                color,
            );
            p.text(
                r.left_center() + EVec2::new(19.0, 12.0) * s,
                Align::LEFT_CENTER,
                scenario.brief(),
                FontId::proportional(14.5 * s),
                MIST,
            );
            let summary = self.record.summary(scenario.token());
            let mark = if summary.as_ref().is_some_and(|r| {
                Honour::challenge(scenario).is_some_and(|h| r.honours.contains(&h))
            }) {
                "★"
            } else if summary.as_ref().is_some_and(|r| r.won > 0) {
                "✓"
            } else if selected {
                "›"
            } else {
                ""
            };
            p.text(
                r.right_top() + EVec2::new(-14., 10.) * s,
                Align::RIGHT_TOP,
                mark,
                FontId::proportional(18.0 * s),
                if mark == "★" { GOLD } else { accent },
            );
            response.on_hover_text(record_text(scenario, summary.as_ref()));
        }

        let scenario = self.chosen_scenario;
        let class = self.theme.class_name(scenario.flagship(), false);
        let brief_top = bottom - 347.0 * s;
        let cap = |dy| Pos2::new(x, brief_top + dy * s);
        let brief_w = right - x;
        let line = format!(
            "{} SYSTEM    /    {}",
            self.theme.star_name().to_uppercase(),
            class.to_uppercase()
        );
        p.text(cap(0.0), Align::LEFT_TOP, line, mono(14.0 * s), accent);
        p.text(
            cap(22.0),
            Align::LEFT_TOP,
            scenario.name(),
            FontId::proportional(54.0 * s),
            WHITE,
        );
        let profile = Rect::from_min_size(
            Pos2::new(right - brief_w * 0.38, brief_top + 16.0 * s),
            EVec2::new(brief_w * 0.38, 70.0 * s),
        );
        self.ship_art
            .draw(ui.ctx(), &p, profile, self.theme, scenario.flagship(), MIST);
        p.text(
            cap(92.0),
            Align::LEFT_TOP,
            scenario.forces(),
            mono(14.0 * s),
            MIST,
        );
        let detail = p.layout(
            scenario.detail().to_owned(),
            FontId::proportional(18.0 * s),
            WHITE,
            brief_w.min(790.0 * s),
        );
        p.galley(cap(128.0), detail, WHITE);
        if let Some(challenge) = Honour::challenge(scenario) {
            let completed = self
                .record
                .summary(scenario.token())
                .is_some_and(|r| r.honours.contains(&challenge));
            let status = if completed { "★" } else { "☆" };
            p.text(
                cap(235.0),
                Align::LEFT_CENTER,
                format!(
                    "{status}   {}    /    {}",
                    challenge.name().to_uppercase(),
                    challenge.citation()
                ),
                mono(14.0 * s),
                GOLD,
            );
        }
        let button = Rect::from_min_size(
            Pos2::new(x, bottom - 58.0 * s),
            EVec2::new(brief_w, 58.0 * s),
        );
        let deploy = ui
            .interact(button, ui.id().with("deploy"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if deploy.hovered() {
            fx::mix(accent, WHITE, 0.26)
        } else {
            accent
        };
        chamfer(&p, button, 11.0 * s, fill, Stroke::NONE);
        let ink = Color32::from_rgb(4, 15, 24);
        p.text(
            button.left_center() + EVec2::new(22.0 * s, 0.0),
            Align::LEFT_CENTER,
            format!("DEPLOY {}", scenario.name().to_uppercase()),
            mono(18.0 * s),
            ink,
        );
        p.text(
            button.right_center() - EVec2::new(22.0 * s, 0.0),
            Align::RIGHT_CENTER,
            "ENTER   →",
            mono(14.0 * s),
            ink,
        );
        if !tight {
            p.text(
                Pos2::new(left, bottom + 31.0 * s),
                Align::LEFT_CENTER,
                if self.audio.muted {
                    "↑ ↓   Mission     ← →   Fleet     M   Unmute"
                } else {
                    "↑ ↓   Mission     ← →   Fleet     M   Mute"
                },
                mono(12.0 * s),
                MIST,
            );
            let run = self.record.summary(scenario.token()).map_or_else(
                || "No sorties logged".into(),
                |r| {
                    format!(
                        "{} wins / {} sorties    ·    Best time {}",
                        r.won,
                        r.played,
                        r.fastest_win.map_or("—".into(), fmt_time)
                    )
                },
            );
            p.text(
                Pos2::new(x, bottom + 31.0 * s),
                Align::LEFT_CENTER,
                run,
                mono(12.0 * s),
                MIST,
            );
        }
        if self.return_to_game.is_some() {
            let r = Rect::from_min_size(
                Pos2::new(right - 214.0 * s, bounds.top() + 20.0 * s),
                EVec2::new(214.0 * s, 34.0 * s),
            );
            let back = ui
                .interact(r, ui.id().with("back"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(r, 3.0, palette.background.gamma_multiply(0.9));
            p.text(
                r.center(),
                Align::CENTER_CENTER,
                "ESC   /   RESUME MISSION",
                mono(13.0 * s),
                if back.hovered() { WHITE } else { accent },
            );
            if back.clicked() || input(egui::Key::Escape) {
                self.resume();
                return false;
            }
            deploy
                .clone()
                .on_hover_text("Deploying replaces your current mission. Esc resumes it.");
        }
        deploy.clicked() || input(egui::Key::Enter)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use luminal_core::world::ShipClass;
    fn frame(
        app: &mut LuminalApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, EVec2::new(1900.0, 1000.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if app.startup(ui) {
                    app.deploy_selected();
                }
            },
        );
        output.textures_delta.clear();
        output
    }
    fn text(output: &egui::FullOutput, label: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + EVec2::new(8.0, 6.0)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"))
    }
    fn click(app: &mut LuminalApp, ctx: &egui::Context, pos: Pos2) {
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }
    #[test]
    fn cycling_fleets_switches_and_reuses_the_matching_cover() {
        use theme::Theme;
        let ctx = egui::Context::default();
        let mut app = LuminalApp::new_with_class(ShipClass::Frigate);
        app.theme = Theme::Luminal;
        let first = frame(&mut app, &ctx, vec![]);
        let displayed = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                        Some(mesh.texture_id)
                    }
                    _ => None,
                })
                .expect("mission cover")
        };
        let first_id = displayed(&first);
        let mut seen = BTreeSet::new();
        for theme in Theme::ALL {
            assert_eq!(app.theme, theme);
            assert!(seen.insert(theme.cover()), "each fleet has different art");
            let output = frame(&mut app, &ctx, vec![]);
            let handle = app.title_textures[theme as usize].as_ref().unwrap();
            assert_eq!(displayed(&output), handle.id());
            for pressed in [true, false] {
                frame(
                    &mut app,
                    &ctx,
                    vec![egui::Event::Key {
                        key: egui::Key::ArrowRight,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                );
            }
        }
        assert_eq!(app.theme, Theme::Luminal);
        app.deploy_selected();
        app.open_missions();
        assert_eq!(displayed(&frame(&mut app, &ctx, vec![])), first_id);
    }
    #[test]
    fn cards_and_theme_deploy_the_selected_scenario_and_survive_restart() {
        let mut app = LuminalApp::new_with_class(ShipClass::Frigate);
        app.theme = theme::Theme::Luminal;
        let ctx = egui::Context::default();
        frame(&mut app, &ctx, vec![]);
        let output = frame(&mut app, &ctx, vec![]);
        click(&mut app, &ctx, text(&output, "Culture"));
        assert_eq!(app.theme, theme::Theme::Culture);
        assert!(
            app.title_textures[app.theme as usize].is_some(),
            "cover switches on click"
        );
        let output = frame(&mut app, &ctx, vec![]);
        click(&mut app, &ctx, text(&output, "02  RAID"));
        assert_eq!(app.chosen_scenario, Scenario::Raid);
        // Preview changes must not instantiate a different game before deployment.
        assert_eq!(
            app.session
                .view(app.role)
                .bodies
                .iter()
                .find(|b| b.controllable)
                .unwrap()
                .ship_class,
            Some(ShipClass::Frigate)
        );
        let output = frame(&mut app, &ctx, vec![]);
        click(&mut app, &ctx, text(&output, "DEPLOY RAID"));
        assert!(!app.selection_pending);
        assert_eq!(app.theme, theme::Theme::Culture);
        assert_eq!(app.chosen_scenario, Scenario::Raid);
        let before = app.session.view(Role::Spectator);
        let player = before.bodies.iter().find(|b| b.id == BodyId(0)).unwrap();
        assert_eq!(
            (player.ship_class, player.faction),
            (Some(ShipClass::Cruiser), ESCORT)
        );
        let station = before
            .bodies
            .iter()
            .find(|b| b.kind == BodyKind::Station)
            .unwrap();
        assert_eq!(station.faction, RAIDER);
        let screen: Vec<_> = before
            .bodies
            .iter()
            .filter(|b| b.faction == RAIDER && b.kind == BodyKind::Ship)
            .map(|b| b.ship_class.unwrap())
            .collect();
        assert_eq!(
            screen,
            vec![ShipClass::Frigate, ShipClass::Frigate, ShipClass::Picket]
        );
        assert_eq!(before.objective.as_ref().unwrap().prize, Some(station.id));
        app.restart_scenario();
        assert_eq!(app.theme, theme::Theme::Culture);
        assert_eq!(app.chosen_scenario, Scenario::Raid);
        for theme in theme::Theme::ALL {
            app.theme = theme;
            app.restart_scenario();
            let after = app.session.view(Role::Spectator);
            assert_eq!(before.bodies.len(), after.bodies.len());
            if theme != theme::Theme::Culture {
                assert_ne!(
                    before.bodies[0].pos, after.bodies[0].pos,
                    "themes use distinct physical systems"
                );
            }
            for (a, b) in before.bodies.iter().zip(&after.bodies) {
                assert_eq!(
                    (a.ship_class, a.magazine, a.damage.damage),
                    (b.ship_class, b.magazine, b.damage.damage),
                    "theme must preserve ship fits"
                );
            }
        }
    }
    #[test]
    fn escort_deploy_fields_destroyers_and_keeps_the_transport_in_frame() {
        let mut app = LuminalApp::new_with_class(ShipClass::Frigate);
        let ctx = egui::Context::default();
        frame(&mut app, &ctx, vec![]);
        let output = frame(&mut app, &ctx, vec![]);
        click(&mut app, &ctx, text(&output, "DEPLOY ESCORT"));
        assert_eq!(app.chosen_class, ShipClass::Destroyer);
        assert!(app.selected == Some(Selection::Body(BodyId(1))));
        assert!(app.inspected == Some(Selection::Body(BodyId(0))));
        let view = app.session.view(Role::Spectator);
        assert_eq!(view.bodies[1].ship_class, Some(ShipClass::Destroyer));
        assert_eq!(view.bodies[2].ship_class, Some(ShipClass::Destroyer));
    }
    #[test]
    fn scenario_cards_fit_a_tall_screen_without_scrolling() {
        // Focused desktop is 2560×2880 at scale 1.6, so the logical panel is 1600×1800.
        let mut app = LuminalApp::new_with_class(ShipClass::Frigate);
        let ctx = egui::Context::default();
        let screen = EVec2::new(1600.0, 1800.0);
        let mut output = egui::FullOutput::default();
        for _ in 0..2 {
            output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
                    ..Default::default()
                },
                |ui| {
                    let _ = app.startup(ui);
                },
            );
            output.textures_delta.clear();
        }
        let last = text(&output, "08  LIFELINE");
        let deploy = text(&output, "DEPLOY ESCORT");
        // The last row and deployment control must both be on screen.
        let card_bottom = last.y + 30.0;
        assert!(card_bottom < screen.y && deploy.y < screen.y);
    }
}
