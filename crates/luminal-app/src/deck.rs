//! The command deck runs down the left edge. Only the information bay
//! switches stations. Time, helm and fire controls keep their hit boxes.
mod icons;
mod signature;
use super::*;
use egui::{Align2 as Align, FontId, Painter, Response};
pub(super) use icons::Icon;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub(super) enum Station {
    Overview,
    Systems,
    Fleet,
    Log,
    Settings,
    Contact,
}

// At 16:10 the 720-point layout has a 432-point deck and a square chart.
// Keep the deck at that width as the chart gains horizontal space.
const PANEL_WIDTH: f32 = 432.;
const MIN_PANEL: f32 = 400.;
const MIN_CHART_HEIGHT: f32 = 0.70;
const PAD: f32 = 17.;
const HEADER: f32 = 43.;
const CLOCK: f32 = 84.;
const HELM: f32 = 113.;
const FIRE: f32 = 190.;
const TABS: f32 = 38.;
const REPORT: f32 = 54.;

pub(super) fn scale(px: EVec2) -> f32 {
    // For a square or nearly square window leave at least 70% of its
    // height for the chart, while keeping the buttons usable in portrait.
    // Egui rounds point coordinates. Quantise the source window before
    // rounding the chart boundary or the zoom can alternate on each frame.
    let px = EVec2::new(px.x.round(), px.y.round());
    let for_chart = ((px.x - (px.y * MIN_CHART_HEIGHT).ceil()) / MIN_PANEL).max(px.x / 1500.);
    (px.y / 720.).min(px.x / 1100.).min(for_chart).max(0.25)
}

pub(super) fn layout(window: Rect, ppp: f32) -> (Rect, Rect) {
    // On narrower windows the deck can give up 32 points to keep the chart
    // square. Snap the shared edge once, even at fractional display scales.
    let panel = (window.width() - window.height()).clamp(MIN_PANEL, PANEL_WIDTH);
    let split = ((window.left() + panel) * ppp).round() / ppp;
    let width = (window.right() - split).max(1.);
    let height = width.clamp(window.height() * MIN_CHART_HEIGHT, window.height());
    let origin = Pos2::new(window.right() - width, window.center().y - height / 2.);
    let map = Rect::from_min_size(origin, EVec2::new(width, height));
    (
        Rect::from_min_max(window.min, Pos2::new(map.left(), window.bottom())),
        map,
    )
}

pub(super) fn child(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    rect: Rect,
) -> egui::Ui {
    let mut sub = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
    sub.set_clip_rect(rect.intersect(ui.clip_rect()));
    sub
}

fn band(r: Rect, y: f32, h: f32) -> Rect {
    Rect::from_min_size(r.min + EVec2::new(0., y), EVec2::new(r.width(), h))
}
fn inset(r: Rect) -> Rect {
    r.shrink2(EVec2::new(PAD, 0.))
}
pub(super) fn cell(r: Rect, index: usize, count: usize, gutter: f32) -> Rect {
    let pitch = (r.width() + gutter) / count as f32;
    Rect::from_min_size(
        r.min + EVec2::new(index as f32 * pitch, 0.),
        EVec2::new(pitch - gutter, r.height()),
    )
}
fn rule(p: &Painter, r: Rect) {
    p.hline(
        r.x_range(),
        r.bottom() - 0.5,
        Stroke::new(1., pal().edge_dim),
    );
}
fn sans(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Keep long names and translations in their own column, including on a 16:10 display.
pub(super) fn caption(
    p: &Painter,
    r: Rect,
    y: f32,
    label: impl ToString,
    mut font: FontId,
    color: Color32,
) {
    let text = label.to_string();
    let mut galley = p.layout_no_wrap(text.clone(), font.clone(), color);
    if galley.size().x > r.width() {
        font.size = (font.size * r.width() / galley.size().x).max(9.);
        galley = p.layout_no_wrap(text, font, color);
    }
    let pos = Pos2::new(r.left(), r.top() + y - 0.5 * galley.size().y);
    p.with_clip_rect(r).galley(pos, galley, color);
}

fn hitbox(
    ui: &egui::Ui,
    r: Rect,
    name: impl std::hash::Hash + std::fmt::Debug,
    enabled: bool,
) -> Response {
    let resp = ui.interact(
        r,
        ui.id().with(name),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn reticle(p: &Painter, at: Pos2, tone: Color32) {
    let stroke = Stroke::new(1.3, tone);
    p.circle_stroke(at, 4.5, stroke);
    for x in [-1., 1.] {
        for y in [-1., 1.] {
            let c = at + EVec2::new(x * 7.5, y * 7.5);
            p.line_segment([c, c - EVec2::new(x * 4., 0.)], stroke);
            p.line_segment([c, c - EVec2::new(0., y * 4.)], stroke);
        }
    }
}
fn nav(p: &Painter, at: Pos2, angle: f32, tone: Color32) {
    let dir = EVec2::angled(angle);
    let points = ship_wedge(at, dir)
        .into_iter()
        .map(|v| at + (v - at) * 0.84)
        .collect();
    p.add(Shape::closed_line(points, Stroke::new(1.5, tone)));
}

pub(super) fn chart_toolbar(plot: Rect) -> Rect {
    Rect::from_min_size(
        plot.right_top() + EVec2::new(-168., 20.),
        EVec2::new(148., 33.),
    )
}

impl LuminalApp {
    pub(super) fn plot_controls(&mut self, ui: &mut egui::Ui, plot: Rect) {
        let row = chart_toolbar(plot);
        for (i, (icon, help)) in [
            (Icon::Track, "Track own ship  [T]"),
            (Icon::Fit, "Frame the whole mission  [F]"),
            (Icon::Out, "Zoom out"),
            (Icon::In, "Zoom in"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = cell(row, i, 4, 5.);
            if icon
                .control(ui, r, help, i == 0 && self.track_player, true, "")
                .on_hover_text(help)
                .clicked()
            {
                self.intro = Intro::Done;
                match i {
                    0 => {
                        self.track_player = !self.track_player;
                        self.fit_pending = false;
                        self.tracking_zoom_hold = 0.;
                    }
                    1 => self.fit_pending = true,
                    _ => {
                        self.tracking_zoom_hold = 10.;
                        self.camera.km_per_px = (self.camera.km_per_px
                            * if i == 2 { 1.5 } else { 1. / 1.5 })
                        .clamp(1e-3, 1e8);
                    }
                }
            }
        }
    }

    fn masthead(&mut self, ui: &egui::Ui, r: Rect) {
        let p = ui.painter();
        let c = r.left_center() + EVec2::new(PAD + 11., 0.);
        p.circle_stroke(c, 11., Stroke::new(1., pal().accent));
        nav(p, c, -0.9, pal().accent);
        p.text(
            c + EVec2::new(24., 0.),
            Align::LEFT_CENTER,
            "L U M I N A L",
            sans(16.),
            pal().text_hi,
        );
        hitbox(ui, cell(r, 0, 2, 0.), "build", false)
            .on_hover_text(format!("Luminal {BUILD_VERSION}\n{}", build_hover()));
        for (i, tip) in ["Sound  [M]", "Flight settings", "Missions  [Esc]"]
            .iter()
            .enumerate()
        {
            let at = r.right_center() - EVec2::new(PAD + 12. + (2 - i) as f32 * 37., 0.);
            let b = Rect::from_center_size(at, EVec2::splat(30.));
            let resp = hitbox(ui, b, tip, true).on_hover_text(*tip);
            let on = resp.hovered() || (i == 1 && self.station == Station::Settings);
            if on {
                p.rect_filled(b, 4., pal().card_raised);
            }
            let color = if on { pal().accent } else { pal().text };
            let stroke = Stroke::new(1.4, color);
            let point = |x, y| at + EVec2::new(x, y);
            match i {
                0 => {
                    p.add(Shape::closed_line(
                        vec![
                            point(-8., -2.),
                            point(-5., -2.),
                            point(-1., -6.),
                            point(-1., 6.),
                            point(-5., 2.),
                            point(-8., 2.),
                        ],
                        stroke,
                    ));
                    if self.audio.muted {
                        for k in [-1., 1.] {
                            p.line_segment([point(2., 3. * k), point(8., -3. * k)], stroke);
                        }
                    } else {
                        for d in [4., 8.] {
                            p.add(Shape::line(
                                (0..=10)
                                    .map(|k| at + EVec2::angled(k as f32 * 0.16 - 0.8) * d)
                                    .collect(),
                                stroke,
                            ));
                        }
                    }
                }
                1 => {
                    p.circle_stroke(at, 5.8, stroke);
                    p.circle_stroke(at, 2., stroke);
                    for n in 0..8 {
                        let v = EVec2::angled(n as f32 * std::f32::consts::FRAC_PI_4);
                        p.line_segment([at + v * 5., at + v * 8.], Stroke::new(2.2, color));
                    }
                }
                _ => {
                    for dy in [-5., 0., 5.] {
                        p.line_segment([point(-7., dy), point(7., dy)], stroke);
                    }
                }
            }
            if resp.clicked() {
                match i {
                    0 => self.toggle_sound(),
                    1 => self.toggle_station(Station::Settings),
                    _ => self.open_missions(),
                }
            }
        }
        rule(p, r);
    }

    pub(super) fn time_bar(&mut self, ui: &mut egui::Ui, v: &View) {
        let r = ui.available_rect_before_wrap();
        let p = ui.painter();
        p.rect_filled(r, 0., fx::mix(pal().card_bg, pal().accent, 0.035));
        rule(p, r);
        let top = inset(band(r, 9., 34.));
        let waiting = self.session.waiting_for_event();
        let live = v.outcome.is_none();
        let stamp = fmt_time(v.outcome.as_ref().map_or(v.time, |o| o.t));
        let time = p.text(
            top.left_center(),
            Align::LEFT_CENTER,
            stamp,
            mono(23.),
            pal().text_hi,
        );
        let state = if !live {
            "ENDED"
        } else if waiting {
            "SEEKING"
        } else if v.paused {
            "PAUSED"
        } else {
            "LIVE"
        };
        let status = Rect::from_min_max(
            Pos2::new(time.right() + 10., top.top()),
            top.right_top() + EVec2::new(-102., 34.),
        );
        caption(
            p,
            status,
            9.,
            state,
            mono(10.),
            if v.paused { pal().warm } else { pal().accent },
        );
        let warp = if v.paused { self.watch.reason } else { None }
            .map_or_else(|| format!("{:.0}×", v.warp), str::to_owned);
        caption(p, status, 23., &warp, mono(10.), pal().text_muted);
        hitbox(ui, status, "clock_reason", false).on_hover_text(warp);
        let run = Rect::from_min_size(top.right_top() - EVec2::new(94., 0.), EVec2::new(44., 34.));
        if Icon::Run
            .control(
                ui,
                run,
                if v.paused { "Run" } else { "Pause" },
                !v.paused,
                live,
                "",
            )
            .on_hover_text("Run or pause  [Space]")
            .clicked()
        {
            self.command(Command::SetPaused(!v.paused));
        }
        let next = run.translate(EVec2::new(50., 0.));
        if Icon::Next.control(ui,next,if waiting {"Stop advancing"}else{"Next event"},waiting,live,"")
            .on_hover_text("Next event  [N]\nAdvance to the next report or stop advancing. Pauses after 24 simulated hours.").clicked(){self.next_event();}
        let mut speeds = inset(band(r, 51., 24.));
        let auto = Rect::from_min_size(
            speeds.right_top() - EVec2::new(94., 0.),
            EVec2::new(94., 22.),
        );
        speeds.max.x = auto.left() - 9.;
        for (i, warp) in std::iter::once(None)
            .chain(WARPS.iter().copied().map(Some))
            .enumerate()
        {
            let pos = cell(speeds, i, WARPS.len() + 1, 1.);
            let selected = warp.map_or(self.auto_speed, |w| !self.auto_speed && v.warp == w);
            let label = match warp {
                None => "Auto".into(),
                Some(1000.) => "1k×".into(),
                Some(w) => format!("{w}×"),
            };
            let resp = hitbox(ui, pos, i, live);
            let color = if selected || resp.hovered() {
                pal().accent
            } else {
                pal().text
            };
            if selected || resp.hovered() {
                p.rect_filled(pos, 4., fx::mix(pal().panel_bg, pal().accent, 0.16));
            }
            p.text(pos.center(), Align::CENTER_CENTER, label, mono(11.5), color);
            if let Some(w) = warp {
                if resp.clicked() {
                    self.command(Command::SetWarp(w));
                }
            } else if resp
                .on_hover_text("Adapt speed to the nearest contact or beacon.")
                .clicked()
            {
                if waiting {
                    self.command(Command::SetPaused(true));
                }
                self.auto_speed = true;
                self.auto_speed_elapsed = 0.;
                if v.warp < AUTO_MIN_WARP {
                    let _ = self
                        .session
                        .command(self.role, Command::SetWarp(AUTO_MIN_WARP));
                }
            }
        }
        if hitbox(ui,auto,"auto_pause",live).on_hover_text("Pause at first position, incoming missiles, hull damage, high heat, rescue or loss of a crew.").clicked() {
            self.watch.enabled = !self.watch.enabled;
            self.watch.update(v,waiting);
        }
        let c = auto.left_center() + EVec2::new(13., 0.);
        p.rect_filled(
            Rect::from_center_size(c, EVec2::new(23., 12.)),
            6.,
            if self.watch.enabled {
                pal().accent.gamma_multiply(0.65)
            } else {
                pal().edge
            },
        );
        p.circle_filled(
            c + EVec2::new(if self.watch.enabled { 5.5 } else { -5.5 }, 0.),
            4.2,
            pal().text_hi,
        );
        p.text(
            auto.right_center(),
            Align::RIGHT_CENTER,
            "Auto pause",
            sans(11.5),
            pal().text,
        );
    }

    fn toggle_station(&mut self, station: Station) {
        self.station = if self.station == station {
            Station::Overview
        } else {
            station
        };
    }

    fn overview(
        &mut self,
        ui: &egui::Ui,
        r: Rect,
        v: &View,
        b: &BodyView,
        contact: Option<&ContactView>,
    ) {
        let p = ui.painter();
        let own = band(r, 0., r.height() * 0.573);
        let target = band(r, own.height(), r.height() - own.height());
        p.rect_filled(own, 0., pal().card_bg);
        let card = inset(own);
        let center = Pos2::new(card.right() - 49., card.center().y - 3.);
        let top = card.center().y - 50.;
        let badge = Pos2::new(card.left() + 8., top + 16.);
        nav(p, badge, -std::f32::consts::FRAC_PI_2, FRIEND);
        let mut desc = Rect::from_min_max(
            Pos2::new(card.left(), top),
            Pos2::new(center.x - 60., top + 100.),
        );
        let mut name_box = desc;
        name_box.min.x = badge.x + 18.;
        let class = b.display_class.as_deref().unwrap_or("Ship");
        let mut class_box = name_box;
        class_box.min.x += p
            .layout_no_wrap(b.name.clone(), sans(18.), pal().text_hi)
            .size()
            .x
            + 9.;
        // Long fleet names get two lines within the same card. Leave the
        // heat gauge and the boundaries of the other stations in place.
        let stacked = class_box.width()
            < p.layout_no_wrap(class.into(), sans(13.), pal().text)
                .size()
                .x;
        if stacked {
            caption(p, name_box, 11., &b.name, sans(17.), pal().text_hi);
            caption(p, name_box, 29., class, sans(12.), pal().text);
        } else {
            caption(p, name_box, 16., &b.name, sans(18.), pal().text_hi);
            caption(p, class_box, 16., class, sans(13.), pal().text);
        }
        let ef = b.emissivity;
        let shaded = b.thermal.heat_fraction() < 0.25
            && b.thrust.length() < 1e-9
            && v.system.stellar_visibility(b.pos, v.time, None) <= 1e-6;
        let mut info = format!("{}  ·  {:.0} g", fmt_speed(b.vel.length()), b.thrust.length() / G0);
        if b.damage.damage.lifeless() {
            info = "LIFELESS HULK".into();
        } else if b.damage.damage.state(System::Mind) == Condition::Destroyed {
            info.push_str(&format!("  ·  {} OFFLINE", self.theme.system(System::Mind)));
        }
        let shift = if stacked { 8. } else { 0. };
        let mut speed = desc;
        if !b.damage.damage.lifeless() {
            speed.max.x -= 148.;
            signature::meter(p, desc.right() - 141., top + 35. + shift, ef, shaded);
        }
        caption(p, speed, 35. + shift, info, mono(10.5), pal().text);
        let d = &b.damage.damage;
        for (i, (label, fraction, tone)) in [
            ("Hull", Some(d.hull / d.hull_max), FRIEND),
            ("Armour", Some(d.armour / d.armour_max.max(1.)), ARMOUR),
            (
                if self.theme == theme::Theme::Luminal {
                    "Screens"
                } else {
                    self.theme.screens()
                },
                b.has_screen.then_some(b.damage.screen_available),
                pal().accent,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = top + 54. + shift + i as f32 * 17.;
            let start = desc.left()
                + if self.theme == theme::Theme::GrimDark {
                    87.
                } else {
                    69.
                };
            let width = desc.right() - start - 44.;
            p.text(
                Pos2::new(desc.left(), y),
                Align::LEFT_CENTER,
                label,
                sans(11.5),
                pal().text,
            );
            let value = fraction.unwrap_or_default().clamp(0., 1.) as f32;
            for n in 0..10 {
                let segment = Rect::from_min_size(
                    Pos2::new(start + width * n as f32 / 10., y - 2.5),
                    EVec2::new(width / 10. - 1.5, 5.),
                );
                p.rect_filled(segment, 0., pal().edge);
                let f = (value * 10. - n as f32).clamp(0., 1.);
                if f > 0. {
                    p.rect_filled(
                        Rect::from_min_size(segment.min, EVec2::new(f * segment.width(), 5.)),
                        0.,
                        tone,
                    );
                }
            }
            let percent = if fraction.is_some() {
                format!("{:.0}%", value * 100.)
            } else {
                "—".into()
            };
            p.text(
                Pos2::new(desc.right(), y),
                Align::RIGHT_CENTER,
                percent,
                mono(11.),
                pal().text_hi,
            );
        }
        let fraction = b.thermal.heat_fraction();
        let net = b.thermal.net_heat_flow();
        let angle = |n: f32| EVec2::angled((135. + 270. * n / 36.).to_radians());
        for i in 0..36 {
            let tint = if (i as f64 + 0.5) > fraction * 36. {
                pal().edge
            } else if i >= 32 {
                DANGER
            } else if i >= 23 {
                pal().warm
            } else {
                pal().accent
            };
            let v = angle(i as f32 + 0.5);
            p.line_segment([center + v * 33., center + v * 40.], Stroke::new(3.6, tint));
        }
        let color = if fraction > 0.9 {
            DANGER
        } else if fraction >= 0.7 {
            pal().warm
        } else {
            pal().text_hi
        };
        p.text(
            center - EVec2::new(0., 5.),
            Align::CENTER_CENTER,
            format!("{:.0}%", fraction * 100.),
            mono(19.),
            color,
        );
        p.text(
            center + EVec2::new(0., 12.),
            Align::CENTER_CENTER,
            "H E A T",
            mono(8.5),
            pal().text,
        );
        let rate = fmt_energy(net.abs()).replace('J', "W");
        p.text(
            center + EVec2::new(0., 38.),
            Align::CENTER_CENTER,
            format!(
                "{}{rate}",
                if net < 0. {
                    "−"
                } else if net > 0. {
                    "+"
                } else {
                    ""
                }
            ),
            mono(10.),
            if net > 0. { pal().warm } else { FRIEND },
        );
        let signature = signature::detail(b, shaded);
        let burn = b.thermal.rated_burn_left().map_or("—".to_owned(), fmt_time);
        let status = if b.thermal.dumping {
            "Radiators open · thrust and lasers offline"
        } else if b.thermal.thrust_factor() < 1. {
            "Thermal thrust limit"
        } else {
            "Select for systems and repair controls"
        };
        let glare: Vec<_> = v
            .contacts
            .iter()
            .filter(|c| bridge::selectable_track(c))
            .filter(|c| {
                c.track.as_ref().is_some_and(|t| {
                    luminal_core::world::terrain::star_separation(&v.system, t.pos, b.pos, v.time)
                        .is_some_and(|r| r < params::SOLAR_GLARE_HALO_RADII.value)
                })
            })
            .map(contact_label)
            .collect();
        let glare = if glare.is_empty() {
            String::new()
        } else {
            format!("\nSun at our back · in glare to {}", glare.join(", "))
        };
        if hitbox(ui,own,"own",true).on_hover_text(format!("{signature}\n\n{status}\nHull {:.0}/{:.0} · armour {:.0}/{:.0}\nHeat {} · rated burn left {burn}{glare}",d.hull,d.hull_max,d.armour,d.armour_max,fmt_energy(b.thermal.heat_j))).clicked(){self.station=Station::Systems;}
        rule(p, own);
        let t = inset(target);
        let c = Pos2::new(t.left() + 8., t.center().y - 19.);
        let color = if contact.is_some() {
            CONTACT
        } else {
            pal().text_muted
        };
        reticle(p, c, color);
        p.line_segment(
            [
                target.left_center() - EVec2::new(-1., 32.),
                target.left_center() + EVec2::new(1., -6.),
            ],
            Stroke::new(3., color),
        );
        let text = contact.map_or("No target".into(), contact_label);
        desc = Rect::from_min_max(
            c + EVec2::new(18., -13.),
            Pos2::new(t.right() - 106., c.y + 13.),
        );
        let id = p.with_clip_rect(desc).text(
            desc.left_center(),
            Align::LEFT_CENTER,
            text,
            sans(17.),
            color,
        );
        desc.min.x = id.right() + 8.;
        if desc.width() > 24. {
            let class = contact.map_or("Select a track", contact_class);
            caption(p, desc, 13., class, sans(13.), pal().text);
        }
        let mut ids: Vec<_> = v
            .contacts
            .iter()
            .filter(|c| bridge::selectable_track(c))
            .map(|c| c.id)
            .collect();
        ids.sort_unstable();
        let index = contact
            .and_then(|t| ids.iter().position(|&id| id == t.id))
            .map_or(0, |n| n + 1);
        p.text(
            Pos2::new(t.right() - 48., c.y),
            Align::CENTER_CENTER,
            format!("{index}/{}", ids.len()),
            mono(10.),
            pal().text,
        );
        for (i, icon) in [Icon::Previous, Icon::Forward].into_iter().enumerate() {
            let r = Rect::from_center_size(
                Pos2::new(t.right() - 82. + 68. * i as f32, c.y),
                EVec2::new(28., 24.),
            );
            if icon
                .control(ui, r, "Cycle contact", false, !ids.is_empty(), "")
                .on_hover_text(if i == 0 {
                    "Previous contact  [Shift+C]"
                } else {
                    "Next contact  [C]"
                })
                .clicked()
            {
                self.cycle_contact(i == 0);
            }
        }
        let tr = contact.and_then(|c| c.track.as_ref());
        let range = tr
            .map(|t| fmt_distance((t.pos - b.pos).length()))
            .unwrap_or_else(|| {
                if contact.is_some() {
                    "Bearing only".into()
                } else {
                    "—".into()
                }
            });
        let closure = tr
            .filter(|_| contact.is_some_and(contact_has_course))
            .map(|t| (b.vel - t.vel).dot((t.pos - b.pos).normalized()));
        let age = contact.map_or("—".to_owned(), |c| {
            format!("{} ago", fmt_age((v.time - c.last_emitted_at).max(0.)))
        });
        let report = if contact.is_some_and(|c| c.stale) {
            "STALE ECHO"
        } else {
            "LAST ECHO"
        };
        for (i, (key, value)) in [
            ("RANGE", range),
            (
                if closure.is_some_and(|c| c < 0.) {
                    "OPENING"
                } else {
                    "CLOSING"
                },
                closure.map_or("—".to_owned(), |c| fmt_speed(c.abs())),
            ),
            (report, age),
        ]
        .into_iter()
        .enumerate()
        {
            let col = cell(t, i, 3, 0.);
            let (x, a) = if i == 2 {
                (col.right(), Align::RIGHT_CENTER)
            } else {
                (col.left(), Align::LEFT_CENTER)
            };
            p.text(
                Pos2::new(x, t.center().y + 5.),
                a,
                key,
                mono(10.5),
                pal().text_muted,
            );
            p.text(
                Pos2::new(x, t.center().y + 22.),
                a,
                value,
                mono(12.5),
                pal().text_hi,
            );
        }
        let mut details = t;
        details.max.x -= 106.;
        if hitbox(ui, details, "details", contact.is_some())
            .on_hover_text("Inspect the latest received track and damage report")
            .clicked()
        {
            self.station = Station::Contact;
        }
        rule(p, target);
    }

    fn contact_station(&mut self, ui: &mut egui::Ui, v: &View, c: Option<&ContactView>) {
        let Some(c) = c else {
            ui.label("Select a contact on the map or press C.");
            return;
        };
        let systems = target_system_report(c, v);
        let state = if systems.is_some_and(|r| r.damage.lifeless()) {
            "LIFELESS HULK"
        } else if c.damage.is_some() && systems.is_none() {
            "STALE ECHO"
        } else {
            "LAST ECHO"
        };
        sub_header(ui, &contact_label(c), Some((state, CONTACT)));
        let thrust = c
            .track
            .as_ref()
            .filter(|_| contact_has_course(c))
            .map(|t| t.accel.length() / G0)
            .filter(|_| {
                systems.is_some_and(|r| r.operating_effectiveness(System::Propulsion) > 0.)
            });
        hud_subject(ui, 2, c.id.0);
        let mut bars = ui.available_rect_before_wrap();
        bars.max.x = bars.left() + 282.;
        bars.max.y = bars.top() + 85.;
        let mut meters = child(ui, "contact_meters", bars);
        compact_status(
            &mut meters,
            c.damage.as_ref(),
            thrust,
            c.resolved_class.map(|c| c.max_g()),
            true,
            c.resolved_class.map(|c| c.scale()),
        );
        let art = Rect::from_min_max(
            bars.right_top(),
            Pos2::new(ui.max_rect().right(), bars.bottom()),
        );
        if let Some(class) = c.resolved_class {
            self.profile(&mut child(ui, "profile", art), class, CONTACT);
        }
        ui.allocate_space(bars.size());
        compact_systems(ui, "target_deck", systems, self.theme);
        if contact_waste_heat(v, c) {
            ui.small("Coasting bearing is waste heat");
        }
        contact_details(ui, v, c);
    }

    fn journal(&self, ui: &mut egui::Ui, rescue: bool) {
        sub_header(ui, if rescue { "RESCUE LOG" } else { "COMBAT LOG" }, None);
        if self.tactical_log.history.is_empty() {
            ui.label("No reports yet.");
        }
        for line in &self.tactical_log.history {
            ui.horizontal_top(|ui| {
                ui.label(
                    egui::RichText::new(fmt_time(line.sim))
                        .monospace()
                        .size(11.)
                        .color(pal().text_muted),
                );
                ui.label(
                    egui::RichText::new(log_text(line))
                        .size(13.)
                        .color(line.color),
                );
            });
        }
    }

    fn report(&mut self, ui: &egui::Ui, r: Rect, rescue: bool) {
        let p = ui.painter();
        let card = inset(r);
        p.rect_filled(r, 0., pal().card_bg);
        let (text, ink, stamp) = if let Some(msg) = &self.last_message {
            (msg.clone(), pal().warm, "ALERT".into())
        } else if let Some(line) = self.tactical_log.lines.front() {
            let strength = TacticalLog::opacity(self.tactical_log.now - line.at);
            (
                log_text(line),
                fx::mix(pal().text, line.color, strength),
                fmt_time(line.sim),
            )
        } else {
            (
                "Awaiting first report".to_owned(),
                pal().text_muted,
                String::new(),
            )
        };
        caption(
            p,
            card,
            14.,
            if rescue { "RESCUE LOG" } else { "COMBAT LOG" },
            mono(10.5),
            pal().text,
        );
        p.text(
            card.right_top() + EVec2::new(0., 14.),
            Align::RIGHT_CENTER,
            if self.station == Station::Log {
                "−"
            } else {
                "+"
            },
            sans(16.),
            pal().text,
        );
        caption(p, card, 34., stamp, mono(10.5), pal().accent);
        let mut detail = card;
        detail.min.x += 65.;
        caption(p, detail, 34., &text, sans(13.), ink);
        if hitbox(ui, r, "open_log", true)
            .on_hover_text(text)
            .clicked()
        {
            self.toggle_station(Station::Log);
        }
    }

    pub(super) fn movement_panel(&mut self, ui: &egui::Ui, v: &View, b: &BodyView) {
        use MovementMode::*;
        let whole = ui.available_rect_before_wrap();
        let r = inset(whole);
        let p = ui.painter();
        let order = b.autopilot.map(|a| a.order);
        let active = order.and_then(MovementMode::of);
        let flying = order.and_then(movement_target);
        let target = self.helm_target(b);
        let target_name = |t: InterceptTarget| match t {
            InterceptTarget::Own(id) => v
                .bodies
                .iter()
                .find(|b| b.id == id)
                .map_or("Lost ship".into(), |b| b.name.clone()),
            InterceptTarget::Contact(id) => v
                .contacts
                .iter()
                .find(|c| c.id == id)
                .map_or("Lost contact".into(), contact_label),
        };
        let title = match b.jump {
            Some(JumpState::Spooling { .. }) => {
                if b.withdrawing {
                    "Withdrawing".into()
                } else {
                    "Spooling for jump".into()
                }
            }
            Some(JumpState::Transit { .. }) => "JUMP IN TRANSIT".into(),
            None if self.jump_select == Some(b.id) => "Select destination on map".into(),
            None => flying
                .map(|t| {
                    format!(
                        "{}  →  {}",
                        active.map_or("HELM", MovementMode::label),
                        target_name(t)
                    )
                })
                .unwrap_or_else(|| match order {
                    Some(Order::Route) => format!(
                        "Route · {} waypoints",
                        b.route.as_ref().map_or(0, |r| r
                            .points
                            .len()
                            .saturating_sub(r.progress.floor() as usize + 1))
                    ),
                    Some(Order::MoveTo { .. }) => "Map destination".into(),
                    Some(Order::Orbit { celestial, .. }) => {
                        format!("Orbit · {}", v.celestials[celestial].name)
                    }
                    _ => {
                        if let Some(m) = self.manual_flight.filter(|m| m.body == b.id) {
                            format!("Free flight · {:.0}%", m.throttle * 100.)
                        } else if b.thrust.length() > 0.001 {
                            "Manual thrust".into()
                        } else {
                            "Coasting".into()
                        }
                    }
                }),
        };
        let status = match b.jump {
            Some(JumpState::Spooling { depart_at, .. }) => fmt_time((depart_at - v.time).max(0.)),
            Some(JumpState::Transit { arrive_at, .. }) => {
                format!("ETA {:.1}s", (arrive_at - v.time).max(0.))
            }
            None if self.jump_select == Some(b.id) => "ESC TO CANCEL".into(),
            None if b.controls.evading => "AUTO EVADE".into(),
            None => b.autopilot.map_or_else(
                || "".into(),
                |ap| match ap.status {
                    AutopilotStatus::Closing { eta, .. } => format!("ETA {}", fmt_time(eta)),
                    AutopilotStatus::Holding => "ON STATION".into(),
                    AutopilotStatus::NoTrack => "TRACK LOST".into(),
                    AutopilotStatus::Passed => "PASS COMPLETE".into(),
                    AutopilotStatus::Manoeuvring
                        if matches!(ap.order, Order::Intercept(InterceptTarget::Contact(_))) =>
                    {
                        "FOLLOWING BEARING".into()
                    }
                    AutopilotStatus::Manoeuvring => "MANOEUVRING".into(),
                },
            ),
        };
        let row = band(r, 8., 20.);
        let at = row.left_center() + EVec2::new(8., 0.);
        p.circle_stroke(at, 7.5, Stroke::new(1., pal().accent));
        p.line_segment(
            [at - EVec2::new(4., -4.), at + EVec2::new(4., -4.)],
            Stroke::new(2., pal().accent),
        );
        p.text(
            at + EVec2::new(17., 0.),
            Align::LEFT_CENTER,
            "HELM",
            mono(13.),
            pal().accent,
        );
        let mut course = row;
        course.min.x += 78.;
        course.max.x -= 123.;
        caption(p, course, 10., &title, mono(12.), pal().text_hi);
        p.text(
            row.right_center(),
            Align::RIGHT_CENTER,
            status,
            mono(10.5),
            pal().text,
        );
        let note = if b.jump.is_some() {
            "Drive offline".into()
        } else {
            target.map_or_else(
                || "Select ship  [C]".to_owned(),
                |t| format!("Order  →  {}", target_name(t)),
            )
        };
        hitbox(ui,row,"course",false).on_hover_text(format!("{title}\n{note}\nHold G over the map to preview a course. Right-click to fly. Shift + right-click adds a waypoint."));
        let strip = band(r, 32., 38.);
        let mut hint = None;
        let drive = b.jump.is_none() && b.damage.operating_effectiveness(System::Propulsion) > 0.;
        let running = v.outcome.is_none();
        for (i, (mode, key, icon)) in [
            (Intercept, "I", Icon::Intercept),
            (Flyby, "3", Icon::Flyby),
            (Alongside, "0", Icon::Alongside),
            (Standoff, "2", Icon::Standoff),
            (Close, "1", Icon::Close),
        ]
        .into_iter()
        .enumerate()
        {
            let slot = cell(strip, i, 7, 6.);
            let check = mode.check(v, b, target);
            let name = format!("{}   [{key}]", self.theme.range(mode));
            let mut tip = format!("{name}\n{}", mode.help());
            if let Err(reason) = check {
                tip.push_str(&format!("\n{reason}"));
            }
            let selected = active == Some(mode)
                && !b
                    .autopilot
                    .is_some_and(|a| a.status == AutopilotStatus::Passed);
            let resp = icon
                .control(ui, slot, &name, selected, check.is_ok() && running, "")
                .on_hover_text(tip);
            if resp.hovered() {
                hint = Some(
                    target.map_or_else(|| name.clone(), |t| format!("{name} → {}", target_name(t))),
                );
            }
            if resp.clicked() {
                self.order_helm(v, b, mode, target);
            }
        }
        let coast = Icon::Coast
            .control(
                ui,
                cell(strip, 5, 7, 6.),
                "Coast",
                order.is_none() && b.thrust.length() < 0.001,
                drive && running,
                "",
            )
            .on_hover_text("Coast · Keep current velocity without thrust.");
        if coast.hovered() {
            hint = Some("COAST".into());
        }
        if coast.clicked() {
            self.command(Command::Coast { body: b.id });
        }
        let stop = Icon::Stop
            .control(
                ui,
                cell(strip, 6, 7, 6.),
                "All stop",
                false,
                drive && running,
                "",
            )
            .on_hover_text("All stop · Brake to rest in the local frame.");
        if stop.hovered() {
            hint = Some("ALL STOP".into());
        }
        if stop.clicked() {
            self.command(Command::AllStop { body: b.id });
        }
        let row = band(r, 75., 31.);
        let jump = v.jumps_enabled && b.ship_class.is_some_and(|c| c.has_jump_drive());
        let x = row.right() - if jump { 192. } else { 103. };
        let mut hint_rect = row;
        hint_rect.max.x = x - 45.;
        let slot =
            |a, w| Rect::from_min_size(Pos2::new(x + a, row.top()), EVec2::new(w, row.height()));
        let silent = b.controls.emcon.is_some();
        let available = b.jump.is_none() && !b.thermal.dumping && !b.damage.damage.lifeless()
            && b.thermal.heat_fraction() < luminal_core::signature::SILENT_HEAT_LIMIT;
        let quiet = Icon::Silent.control(ui, slot(-40., 38.), "Silent running", silent,
            running && (silent || available), "").on_hover_text(signature::silent_help(b));
        if quiet.hovered() { hint = Some("SILENT RUNNING   [Q]".into()); }
        if quiet.clicked() { self.command(Command::Emcon { body: b.id, silent: !silent }); }
        let ping=Icon::Ping.control(ui,slot(0.,38.),"Ping",false,running && b.damage.operating_effectiveness(System::Active)>0.,"")
            .on_hover_text(format!("Ping  [P]\nBreak silent running and flare before the echo returns.\nMissile echoes reach {:.0} ls at a sensor rating of 100.", params::MISSILE_PING_LS.value));
        if ping.hovered() {
            hint = Some("PING   [P]".into());
        }
        if ping.clicked() {
            self.command(Command::Ping { body: b.id });
        }
        let decoy=Icon::Decoy.control(ui,slot(40.,57.),"Decoy",false,running && b.decoys>0 && b.jump.is_none(),&format!("×{}",b.decoys))
            .on_hover_text(format!("Decoy  [D]\nRelease a decoy on your current burn for {:.0} minutes. Change course behind it. A close inspection or any hit exposes it.",params::DECOY_BURN_S.value/60.));
        if decoy.hovered() {
            hint = Some("DECOY   [D]".into());
        }
        if decoy.clicked() {
            self.command(Command::DeployDecoy { body: b.id });
        }
        if jump {
            let selecting = self.jump_select == Some(b.id);
            let recovery = (b.jump_ready_at - v.time).max(0.);
            let spooling = matches!(b.jump, Some(JumpState::Spooling { .. }));
            let label = if spooling || selecting {
                "Cancel"
            } else {
                self.theme.jump()
            };
            let badge = if spooling || selecting {
                "Cancel".into()
            } else if recovery > 0. {
                fmt_time(recovery)
            } else {
                "Jump".into()
            };
            let ready = spooling
                || selecting
                || (b.jump.is_none()
                    && recovery <= 0.
                    && b.damage.operating_effectiveness(System::Jump) > 0.);
            let help = if spooling {
                "Cancel jump. Screens recharge from zero. Wingmen cancel after receiving the order."
            } else {
                "Choose a chart position within 50 AU. Spool for one hour, preserving velocity. Large wingmen follow. Six-hour recovery. Right-click or Esc cancels selection."
            };
            let resp = Icon::Jump
                .control(
                    ui,
                    slot(99., 93.),
                    label,
                    selecting || spooling,
                    running && ready,
                    &badge,
                )
                .on_hover_text(format!("{label}\n{help}"));
            if resp.hovered() {
                hint = Some(if recovery > 0. {
                    "Jump recovery".to_owned()
                } else {
                    label.into()
                });
            }
            if resp.clicked() {
                if spooling {
                    self.command(Command::CancelJump { body: b.id });
                } else {
                    self.jump_select = if selecting { None } else { Some(b.id) };
                    self.manual_flight = None;
                }
            }
        }
        let hint_color = if hint.is_some() {
            pal().accent
        } else {
            pal().text
        };
        caption(
            p,
            hint_rect,
            15.,
            hint.as_deref().unwrap_or(&note),
            mono(11.5),
            hint_color,
        );
        rule(p, whole);
    }

    fn tabs(&mut self, ui: &egui::Ui, r: Rect) {
        let p = ui.painter();
        p.rect_filled(r, 0., pal().well_bg);
        for (i, (station, label)) in [
            (Station::Overview, "Overview"),
            (Station::Systems, "Systems"),
            (Station::Fleet, "Fleet"),
            (Station::Log, "Log"),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = cell(r, i, 4, 0.);
            let resp = hitbox(ui, rect, station as usize, true);
            let active = self.station == station;
            let tone = if active || resp.hovered() {
                pal().accent
            } else {
                pal().text
            };
            if active || resp.hovered() {
                p.rect_filled(rect, 0., fx::mix(pal().card_bg, tone, 0.06));
            }
            if active {
                p.hline(
                    rect.x_range(),
                    rect.bottom() - 1.,
                    Stroke::new(2., pal().accent),
                );
            }
            p.text(rect.center(), Align::CENTER_CENTER, label, sans(14.), tone);
            if resp.clicked() {
                self.station = station;
            }
        }
    }

    fn info_station(
        &mut self,
        ui: &mut egui::Ui,
        r: Rect,
        v: &View,
        b: Option<&BodyView>,
        target: Option<&ContactView>,
    ) -> bool {
        let mut restart = false;
        if self.station == Station::Overview
            && let Some(b) = b
        {
            self.overview(ui, r, v, b, target);
            return false;
        }
        let rect = r.shrink2(EVec2::new(PAD, 8.));
        let mut area = child(ui, ("station", self.station as usize), rect);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut area, |ui| match self.station {
                Station::Settings => {
                    let mut options = ui.available_rect_before_wrap();
                    options.max.x = options.left() + 211.;
                    let mut controls = child(ui, "settings", options);
                    controls.spacing_mut().item_spacing.y = 8.;
                    self.flight_settings(&mut controls);
                    let mut side = rect;
                    side.min.x = options.right() + 10.;
                    let mut other = child(ui, "retry", side);
                    other.label(
                        egui::RichText::new("FLIGHT SETTINGS")
                            .monospace()
                            .color(pal().accent),
                    );
                    other.small(self.theme.music_title());
                    other.add_space(8.);
                    if other.button("Back to overview").clicked() {
                        self.station = Station::Overview;
                    }
                    other.add_space(8.);
                    restart = tac_button(
                        &mut other,
                        "RETRY SAME MAP",
                        EVec2::new(side.width(), 25.),
                        pal().warm,
                        false,
                        true,
                    )
                    .on_hover_text(format!("Restart this mission with seed {}", self.seed))
                    .clicked();
                }
                Station::Contact => self.contact_station(ui, v, target),
                Station::Fleet if let Some(ship) = b => {
                    sub_header(
                        ui,
                        "FLEET ORDERS",
                        Some(("LIGHT-SPEED DELAY", pal().text_muted)),
                    );
                    self.fleet_controls(ui, v, ship);
                }
                Station::Systems if let Some(ship) = b => {
                    hud_subject(ui, 1, ship.id.0);
                    self.central_controls(ui, ship, v);
                    compact_systems(ui, "own_deck", Some(ship.damage), self.theme);
                }
                _ => self.journal(ui, v.rescue.is_some()),
            });
        rule(ui.painter(), r);
        restart
    }

    pub(super) fn flight_deck(&mut self, ui: &mut egui::Ui, v: &View) -> bool {
        let deck = ui.available_rect_before_wrap();
        ui.painter().rect_filled(deck, 0., pal().panel_bg);
        if let Some(replay) = &mut self.debrief {
            if replay.deck(
                &mut child(ui, "replay", deck.shrink(PAD)),
                v.outcome.as_ref(),
            ) {
                self.debrief = None;
                self.fit_pending = true;
            }
            return false;
        }
        self.masthead(ui, band(deck, 0., HEADER));
        self.time_bar(&mut child(ui, "clock", band(deck, HEADER, CLOCK)), v);
        let top = HEADER + CLOCK;
        let bottom = deck.height() - REPORT;
        self.report(ui, band(deck, bottom, REPORT), v.rescue.is_some());
        let ship = v
            .bodies
            .iter()
            .find(|b| b.controllable && Some(b.faction) == self.own_faction());
        let contact = match self.inspected {
            Some(Selection::Contact(id)) => v.contacts.iter().find(|c| c.id == id),
            _ => None,
        };
        if let Some(rescue) = &v.rescue {
            let bay = band(deck, top, bottom - top);
            if self.station == Station::Overview {
                self.rescue_deck(&mut child(ui, "rescue", bay), v, rescue);
                return false;
            }
            let close = band(bay, bay.height() - 40., 32.).shrink2(EVec2::new(PAD, 0.));
            if hitbox(ui, close, "back_to_rescue", true).clicked() {
                self.station = Station::Overview;
            }
            ui.painter().text(
                close.center(),
                Align::CENTER_CENTER,
                "Back to rescue",
                sans(14.),
                pal().accent,
            );
            return self.info_station(ui, band(bay, 0., bay.height() - 48.), v, ship, contact);
        }
        let fire = bottom - FIRE;
        let helm = fire - HELM;
        let tabs = helm - TABS;
        // Fixed allocations isolate both rows of commands from long logs,
        // wide ship names, scrollable reports and optional fleet controls.
        self.tabs(ui, band(deck, tabs, TABS));
        let restart = self.info_station(ui, band(deck, top, tabs - top), v, ship, contact);
        if let Some(ship) = ship {
            self.movement_panel(&child(ui, "helm", band(deck, helm, HELM)), v, ship);
            let head = inset(band(deck, fire + 4., 24.));
            reticle(
                ui.painter(),
                head.left_center() + EVec2::new(8., 0.),
                pal().accent,
            );
            ui.painter().text(
                head.left_center() + EVec2::new(25., 0.),
                Align::LEFT_CENTER,
                "FIRE CONTROL",
                mono(13.),
                pal().accent,
            );
            let mut title = contact.map_or_else(String::new, |c| {
                format!(
                    "{}  ·  {}",
                    contact_label(c),
                    if c.stale {
                        "Stale".into()
                    } else {
                        c.track.as_ref().map_or_else(
                            || "Bearing".into(),
                            |t| fmt_distance((t.pos - ship.pos).length()),
                        )
                    }
                )
            });
            if contact.is_some_and(|c| c.active_fire_control > 0.) {
                title.push_str("  ·  PING");
            }
            if contact.is_some_and(|c| self.hostile_ping_visible(v, c.id, ui.input(|i| i.time))) {
                title.push_str("  ·  PINGING");
            }
            if ship.interference_remaining > 0. {
                title.push_str(&format!("  ·  -15% {:.0}s", ship.interference_remaining));
            }
            let mut designation = head;
            designation.min.x += 145.;
            caption(
                ui.painter(),
                designation,
                12.,
                title,
                mono(11.),
                pal().text_hi,
            );
            if hitbox(ui, designation, "cycle", true)
                .on_hover_text("Cycle contact  [C] · Hold Shift for previous")
                .clicked()
            {
                self.cycle_contact(ui.input(|i| i.modifiers.shift));
            }
            let mut weapons = child(ui, "weapons", inset(band(deck, fire + 30., FIRE - 32.)));
            self.compact_weapons(&mut weapons, v, ship);
        }
        ui.painter().vline(
            deck.right() - 0.5,
            deck.y_range(),
            Stroke::new(1., pal().edge),
        );
        restart
    }
}
fn log_text(line: &LogLine) -> String {
    if line.count > 1 {
        format!("{}  ·  {} reports", line.text, line.count)
    } else {
        line.text.clone()
    }
}
