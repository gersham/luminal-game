//! Vector symbols share a 24-point drawing grid. The icon's identity is
//! independent of the translated name, stock count or countdown painted by it.
use super::*;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) enum Icon {
    Run,
    Next,
    Track,
    Fit,
    Out,
    In,
    Previous,
    Forward,
    Intercept,
    Flyby,
    Alongside,
    Standoff,
    Close,
    Coast,
    Stop,
    Silent,
    Ping,
    Decoy,
    Jump,
    Long,
    Short,
    Auto,
    Direct,
    Hold,
    Aim,
    Projector,
    Cancel,
}

impl Icon {
    pub(crate) fn id(self) -> egui::Id {
        egui::Id::new(("flight action", self))
    }

    fn draw(self, p: &Painter, c: Pos2, size: f32, color: Color32, active: bool) {
        let scale = size / 24.;
        let v = |x: f32, y: f32| c + EVec2::new(x, y) * scale;
        let stroke = Stroke::new((1.7 * scale).max(1.2), color);
        let path = |points: &[(f32, f32)]| {
            p.add(Shape::line(
                points.iter().map(|&(x, y)| v(x, y)).collect(),
                stroke,
            ));
        };
        let dot = |x, y, r: f32| {
            p.circle_filled(v(x, y), r * scale, color);
        };
        let ring = |x, y, r: f32| {
            p.circle_stroke(v(x, y), r * scale, stroke);
        };
        let arc = |x, y, r: f32, a: f32, b: f32| {
            p.add(Shape::line(
                (0..=20)
                    .map(|i| {
                        v(x, y)
                            + EVec2::angled((a + (b - a) * i as f32 / 20.).to_radians())
                                * (r * scale)
                    })
                    .collect(),
                stroke,
            ));
        };
        let arrow = |x: f32, y: f32| path(&[(x - 4., y), (x, y), (x, y + 4.)]);
        use Icon::*;
        match self {
            Run if active => {
                for x in [-3., 3.] {
                    p.line_segment([v(x, -7.), v(x, 7.)], Stroke::new(4. * scale, color));
                }
            }
            Next if active => {
                p.rect_filled(Rect::from_two_pos(v(-7., -7.), v(7., 7.)), 1.5, color);
            }
            Run | Next => {
                let dx = if self == Next { -2. } else { 0. };
                p.add(Shape::convex_polygon(
                    vec![v(-5. + dx, -8.), v(8. + dx, 0.), v(-5. + dx, 8.)],
                    color,
                    Stroke::NONE,
                ));
                if self == Next {
                    path(&[(9., -8.), (9., 8.)]);
                }
            }
            Fit => {
                for s in [-1., 1.] {
                    for t in [-1., 1.] {
                        path(&[(s * 4., t * 9.), (s * 9., t * 9.), (s * 9., t * 4.)]);
                    }
                }
            }
            Track | Direct => {
                ring(0., 0., 7.);
                for s in [-1., 1.] {
                    path(&[(0., s * 5.), (0., s * 11.)]);
                    path(&[(s * 5., 0.), (s * 11., 0.)]);
                }
                dot(0., 0., 1.6);
            }
            In | Out => {
                path(&[(-7., 0.), (7., 0.)]);
                if self == In {
                    path(&[(0., -7.), (0., 7.)]);
                }
            }
            Previous | Forward => {
                let s = if self == Previous { -1. } else { 1. };
                path(&[(-3. * s, -6.), (3. * s, 0.), (-3. * s, 6.)]);
            }
            Intercept => {
                ring(4., -4., 6.);
                dot(4., -4., 1.6);
                path(&[(-10., 10.), (-0.5, 0.5)]);
                arrow(-1., 1.);
            }
            Flyby => {
                ring(3., 4., 4.);
                arc(5., 9., 15., 180., 270.);
                path(&[(5., -6.), (10., -6.)]);
                path(&[(6., -10.), (10., -6.), (6., -2.)]);
            }
            Alongside => {
                for x in [-5., 5.] {
                    path(&[(x, 9.), (x, -8.)]);
                    path(&[(x - 3.5, -4.), (x, -8.), (x + 3.5, -4.)]);
                }
            }
            Standoff | Close => {
                dot(0., 0., 2.);
                for s in [-1., 1.] {
                    let tip = if self == Close { 4. } else { 10. };
                    let base = 14. - tip;
                    path(&[(base * s, 0.), (tip * s, 0.)]);
                    path(&[(base * s, -4.5), (tip * s, 0.), (base * s, 4.5)]);
                }
            }
            Coast => {
                path(&[(-10., -3.), (-5., -3.)]);
                path(&[(-8., 3.), (-5., 3.)]);
                path(&[(-2., -7.), (10., 0.), (-2., 7.), (0., 0.), (-2., -7.)]);
            }
            Stop => {
                p.rect_stroke(
                    Rect::from_two_pos(v(-7., -7.), v(7., 7.)),
                    1.5,
                    stroke,
                    StrokeKind::Middle,
                );
            }
            Silent => {
                // A closed eye, with the same line weight as the ping arcs.
                arc(0., -5., 10., 25., 155.);
                for a in [48_f32, 90., 132.] {
                    let dir = EVec2::angled(a.to_radians()) * scale;
                    p.line_segment([v(0., -5.) + dir * 10., v(0., -5.) + dir * 14.], stroke);
                }
                if active {
                    path(&[(-5., -5.), (5., -5.)]);
                }
            }
            Ping => {
                dot(0., 0., 2.);
                for angle in [0., 180.] {
                    for r in [6., 10.] {
                        arc(0., 0., r, angle - 50., angle + 50.);
                    }
                }
            }
            Decoy => {
                for (x, y) in [(-6., 4.), (5., 5.), (0., -5.)] {
                    ring(x, y, 4.);
                }
            }
            Jump => {
                for x in [-5., 4.] {
                    path(&[(x - 3., -8.), (x + 4., 0.), (x - 3., 8.)]);
                }
            }
            Long | Short => {
                if active {
                    ring(0., 0., 8.5);
                    path(&[(0., -5.), (0., 0.), (4., 2.)]);
                } else {
                    path(&[(-10., -1.), (10., -10.), (1., 10.), (-1., 1.), (-10., -1.)]);
                    path(&[(-1., 1.), (9., -9.)]);
                }
            }
            Auto => {
                arc(0., 0., 9., -40., 230.);
                path(&[(-9., -7.), (-5., -7.), (-5., -11.)]);
                path(&[(-3.5, 4.), (0., -4.), (3.5, 4.)]);
                path(&[(-2., 1.), (2., 1.)]);
            }
            Hold => {
                ring(0., 0., 9.);
                path(&[(-6., -6.), (6., 6.)]);
            }
            Aim => {
                ring(0., 0., 9.);
                ring(0., 0., 5.);
                dot(0., 0., 1.5);
            }
            Projector => path(&[
                (-11., 0.),
                (-6., 0.),
                (-3., -7.),
                (2., 8.),
                (5., 0.),
                (11., 0.),
            ]),
            Cancel => {
                path(&[(-6., -6.), (6., 6.)]);
                path(&[(6., -6.), (-6., 6.)]);
            }
        }
    }

    pub(crate) fn control(
        self,
        ui: &egui::Ui,
        r: Rect,
        name: &str,
        active: bool,
        enabled: bool,
        badge: &str,
    ) -> Response {
        let mut resp = ui.interact(
            r,
            self.id(),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
        if enabled {
            resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let p = ui.painter();
        let hover = enabled && resp.hovered();
        let primary = self == Self::Run && enabled;
        let warm = matches!(self, Self::Long | Self::Short | Self::Cancel);
        let accent = if warm { pal().warm } else { pal().accent };
        let framed = matches!(
            self,
            Self::Next | Self::In | Self::Out | Self::Fit | Self::Track
        );
        let tone = if primary {
            pal().panel_bg
        } else if !enabled {
            pal().text_muted.gamma_multiply(0.80)
        } else if active || hover || warm {
            accent
        } else {
            pal().text
        };
        if primary {
            p.rect_filled(r, 6., if hover { pal().text_hi } else { accent });
        } else if active || hover || framed || warm && enabled {
            let amount = if resp.is_pointer_button_down_on() {
                0.28
            } else if active || hover {
                0.16
            } else if warm {
                0.08
            } else {
                0.02
            };
            p.rect_filled(r, 5., fx::mix(pal().card_bg, accent, amount));
            if framed || active || hover {
                p.rect_stroke(
                    r,
                    5.,
                    Stroke::new(
                        1.,
                        if hover || active {
                            accent.gamma_multiply(0.7)
                        } else {
                            pal().edge
                        },
                    ),
                    StrokeKind::Inside,
                );
            }
        }
        let size = (r.height() * 0.64).clamp(15., 24.);
        let mut at = r.center();
        let label = p.layout_no_wrap(badge.to_string(), mono(11.5), tone);
        if !badge.is_empty() {
            at.x -= (label.size().x + 6.) * 0.5;
            p.galley(
                at + EVec2::new(size * 0.5 + 6., -0.5 * label.size().y),
                label,
                tone,
            );
        }
        self.draw(p, at, size, tone, active);
        resp
    }
}
