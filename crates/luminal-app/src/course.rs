//! Hold G to test a point on the map without replacing the active order.
//! The line is an estimate with the present drive limit held constant. It
//! doesn't forecast damage, future heat or the collision-avoidance pilot.
use super::*;
use luminal_core::{autopilot::move_to, kinematics::advance};

struct Preview {
    path: Vec<Vec2>,
    brake: Option<usize>,
    eta: f64,
}

fn preview(view: &View, ship: &BodyView, point: Vec2) -> Result<Preview, &'static str> {
    let limit = ship.navigation_accel;
    if limit <= 0. || ship.jump.is_some() {
        return Err("DRIVE UNAVAILABLE");
    }
    if view.system.inside(point, view.time, 1.05).is_some() {
        return Err("INSIDE EXCLUSION ZONE");
    }
    let frame = view.system.frame_for(point, view.time);
    let offset = point - view.system.state(frame, view.time).pos;
    let mut state = State {
        pos: ship.pos,
        vel: ship.vel,
    };
    let mut path = Vec::with_capacity(81);
    path.push(state.pos);
    let mut brake = None;
    let mut elapsed = 0.;
    // Sample a bounded number of guidance steps, refining during braking.
    // Use proper acceleration and a moving celestial frame, as in the helm.
    for i in 0..80 {
        let t = view.time + elapsed;
        let body = view.system.state(frame, t);
        let target = State {
            pos: body.pos + offset,
            vel: body.vel,
        };
        let g = view.system.gravity(state.pos, t);
        let guidance = move_to(state, target, view.system.accel(frame, t) - g, limit);
        if guidance.gap < 1.0 && guidance.rel_speed < 0.01 {
            break;
        }
        let dt = (guidance.eta / ((48 - i).max(5) as f64)).clamp(0.1, 86400.);
        if (state.vel - body.vel).dot(guidance.thrust) < 0. {
            brake.get_or_insert(path.len() - 1);
        }
        let next = advance(state, guidance.thrust + g, dt);
        // Stop at the first estimated arrival. Very long guidance steps can
        // overshoot at high speed. Don't plot an artificial reverse leg.
        let next_dest = view.system.state(frame, t + dt).pos + offset;
        if (next_dest - next.pos).dot(target.pos - state.pos) <= 0.
            && guidance.gap < limit * dt * dt * 2.
        {
            path.push(next_dest);
            elapsed += dt;
            break;
        }
        state = next;
        path.push(state.pos);
        elapsed += dt;
        if guidance.eta < 12. {
            elapsed += guidance.eta;
            break;
        }
    }
    Ok(Preview {
        path,
        brake,
        eta: elapsed,
    })
}

pub(super) fn draw(
    p: &egui::Painter,
    cam: &Camera,
    rect: Rect,
    view: &View,
    ship: &BodyView,
    point: Vec2,
) {
    let at = to_screen(cam, rect, point);
    let mut color = pal().accent;
    let (title, line) = match preview(view, ship, point) {
        Err(why) => {
            color = DANGER;
            (why.to_owned(), "Choose another destination".to_owned())
        }
        Ok(plan) => {
            let mut path: Vec<_> = plan.path.iter().map(|&v| to_screen(cam, rect, v)).collect();
            if let Some(idx) = plan.brake {
                let stop = path[idx];
                p.add(Shape::line(
                    path[idx..].to_vec(),
                    Stroke::new(1.7, pal().warm),
                ));
                p.circle_stroke(stop, 4., Stroke::new(1.5, pal().warm));
                if stop.distance(at) > 48. {
                    p.text(
                        stop + EVec2::new(0., -9.),
                        egui::Align2::CENTER_BOTTOM,
                        "BRAKE",
                        mono(10.),
                        pal().warm,
                    );
                }
                path.truncate(idx + 1);
            }
            if path.len() > 1 {
                p.add(Shape::line(path, Stroke::new(1.7, color)));
            }
            (
                format!(
                    "{}   /   ETA ~{}",
                    fmt_distance((point - ship.pos).length()),
                    fmt_age(plan.eta)
                ),
                format!(
                    "At {:.0} g   ·   Right-click to fly",
                    ship.navigation_accel / G0
                ),
            )
        }
    };
    p.circle_stroke(at, 9., Stroke::new(1.5, color));
    let size = EVec2::new(250., 48.);
    let origin = at
        + EVec2::new(
            if at.x + 270. > rect.right() {
                -266.
            } else {
                16.
            },
            if at.y + 68. > rect.bottom() {
                -64.
            } else {
                16.
            },
        );
    let card = Rect::from_min_size(origin, size);
    chamfer(p, card, 6., pal().panel_bg, Stroke::new(1., color));
    p.text(
        origin + EVec2::new(12., 14.),
        egui::Align2::LEFT_CENTER,
        title,
        mono(12.),
        color,
    );
    p.text(
        origin + EVec2::new(12., 33.),
        egui::Align2::LEFT_CENTER,
        line,
        mono(11.),
        pal().text,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn course_preview_shows_a_braking_leg_and_never_orders_the_ship() {
        let app = LuminalApp::new_with_scenario(
            Scenario::Lifeline,
            ShipClass::Picket,
            theme::Theme::Luminal,
        );
        let view = app.session.view(app.role);
        let ship = &view.bodies[0];
        let goal = view.rescue.unwrap().boats[0].pos;
        let plan = preview(&view, ship, goal).unwrap();
        assert!(plan.brake.is_some_and(|i| i > 0));
        assert!(plan.eta > 3000. && plan.eta < 4800., "{}", plan.eta);
        assert!((*plan.path.last().unwrap() - goal).length() < 150_000.);
        assert!(app.session.view(app.role).bodies[0].autopilot.is_none());
        let mut b = ship.clone();
        b.navigation_accel = 0.;
        assert!(preview(&view, &b, goal).is_err());
        assert!(preview(&view, ship, view.celestials[0].pos).is_err());
    }
}
