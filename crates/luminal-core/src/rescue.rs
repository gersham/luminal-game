//! Lifeline. Fixed beacons have published air limits. Only the pilot's own
//! position and speed enter a transfer, even when advancing to the next event.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Aboard,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lifeboat {
    pub name: &'static str,
    pub pos: Vec2,
    pub air_until: f64,
    pub docking_since: Option<f64>,
    pub rescued_at: Option<f64>,
}

impl Lifeboat {
    pub fn status(&self, time: f64) -> Status {
        if self.rescued_at.is_some_and(|at| at <= time) {
            Status::Aboard
        } else if time >= self.air_until {
            Status::Lost
        } else {
            Status::Waiting
        }
    }

    fn transfer(&mut self, state: State, time: f64) {
        let in_range = (state.pos - self.pos).length() <= Rescue::RADIUS;
        if !in_range || state.vel.length() > Rescue::MAX_SPEED {
            self.docking_since = None;
            return;
        }
        let start = *self.docking_since.get_or_insert(time);
        if time - start >= Rescue::TRANSFER {
            self.rescued_at = Some(time);
            self.docking_since = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rescue {
    pub boats: [Lifeboat; 3],
    pub gate: Vec2,
}

impl Rescue {
    pub const RADIUS: f64 = 150_000.0;
    pub const MAX_SPEED: f64 = 80.0;
    pub const TRANSFER: f64 = 60.0;
    pub const CLOSES: f64 = 5.0 * 3600.0;
    pub const REQUIRED: usize = 2;

    pub(crate) fn new(origin: Vec2, rng: &mut Rng) -> Self {
        let flip = if rng.uniform() < 0.5 { -1.0 } else { 1.0 };
        let mut boat = |name, x, y, hours: f64| Lifeboat {
            name,
            pos: origin
                + Vec2::new(
                    x + 0.004 * (rng.uniform() - 0.5),
                    flip * (y + 0.004 * (rng.uniform() - 0.5)),
                ) * AU,
            air_until: (hours * 3600.0).round(),
            docking_since: None,
            rescued_at: None,
        };
        Self {
            boats: [
                boat("Kite", 0.028, 0.021, 1.45),
                boat("Lark", 0.038, -0.018, 2.7),
                boat("Wren", 0.067, 0.012, 4.4),
            ],
            gate: origin + Vec2::new(0.094, -0.006 * flip) * AU,
        }
    }

    pub fn aboard(&self) -> usize {
        self.boats.iter().filter(|b| b.rescued_at.is_some()).count()
    }
}

impl World {
    pub(super) fn rescue_frame(&mut self) {
        if self.outcome.is_some() {
            return;
        }
        let Some(goal) = self.objective.as_ref() else {
            return;
        };
        let Some(state) = self.state(goal.protect, self.time) else {
            return;
        };
        let Some(rescue) = &mut self.rescue else {
            return;
        };
        let t = self.time;
        for boat in &mut rescue.boats {
            if boat.rescued_at.is_some() || t > boat.air_until {
                continue;
            }
            // Inclusive. The last second of air can complete a transfer.
            boat.transfer(state, t);
            let message = match boat.status(t) {
                Status::Aboard => format!("{} crew aboard", boat.name),
                Status::Lost => {
                    boat.docking_since = None;
                    format!("{} life support expired", boat.name)
                }
                Status::Waiting => continue,
            };
            self.notices
                .entry(goal.defender)
                .or_default()
                .push((t, message));
        }
        let saved = rescue.aboard();
        let lost = rescue
            .boats
            .iter()
            .filter(|b| b.status(t) == Status::Lost)
            .count();
        if saved >= Rescue::REQUIRED && (state.pos - rescue.gate).length() <= Rescue::RADIUS {
            self.decide(
                goal.defender,
                format!("{saved} of 3 crews through the rescue gate"),
            );
        } else if rescue.boats.len() - lost < Rescue::REQUIRED {
            self.decide(goal.attacker, "Too few lifeboats still have air".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::{ESCORT, RAIDER, Scenario};

    fn start(seed: u64) -> World {
        Scenario::Lifeline.build(seed, crate::sol::system(seed))
    }

    #[test]
    fn interrupted_docking_requires_a_full_minute_again() {
        let mut w = start(42);
        let mut boat = w.rescue.take().unwrap().boats[0];
        let state = State {
            pos: boat.pos,
            vel: Vec2::ZERO,
        };
        boat.transfer(state, 1.0);
        boat.transfer(
            State {
                vel: Vec2::new(81.0, 0.0),
                ..state
            },
            59.0,
        );
        boat.transfer(state, 60.0);
        boat.transfer(state, 100.0);
        assert_eq!(boat.rescued_at, None);
        boat.transfer(state, 120.0);
        assert_eq!(boat.rescued_at, Some(120.0));
        assert_eq!(boat.status(119.0), Status::Waiting);
        assert_eq!(boat.status(20_000.0), Status::Aboard);
    }

    #[test]
    fn gate_alone_never_wins_and_a_missed_window_is_final() {
        let mut w = start(42);
        let gate = w.rescue.unwrap().gate;
        w.set_move(BodyId(0), gate).unwrap();
        w.advance_to(Rescue::CLOSES + 10.0);
        assert_eq!(w.outcome.as_ref().unwrap().winner, RAIDER);
        assert_eq!(w.outcome.unwrap().t, w.rescue.unwrap().boats[1].air_until);
        let mut w = start(42);
        for b in &mut w.rescue.as_mut().unwrap().boats[..2] {
            b.rescued_at = Some(0.0);
        }
        w.advance_to(Rescue::CLOSES + 100.0);
        assert_eq!(w.outcome.unwrap().t, Rescue::CLOSES);
    }

    #[test]
    fn helm_can_save_two_or_risk_a_third() {
        for route in [&[0, 1, 2][..], &[1, 2], &[0, 1]] {
            for seed in [1, 42, 79] {
                let mut w = start(seed);
                let mission = w.rescue.unwrap();
                for &i in route {
                    let boat = mission.boats[i];
                    w.set_move(BodyId(0), boat.pos).unwrap();
                    while w.time < boat.air_until && w.rescue.unwrap().boats[i].rescued_at.is_none()
                    {
                        w.advance_to(w.time + 5.0);
                    }
                    assert!(
                        w.rescue.unwrap().boats[i].rescued_at.is_some(),
                        "{}",
                        boat.name
                    );
                }
                w.set_move(BodyId(0), mission.gate).unwrap();
                w.advance_to(Rescue::CLOSES + 10.0);
                let outcome = w.outcome.unwrap();
                assert_eq!(outcome.winner, ESCORT, "seed {seed} {route:?}");
                assert_eq!(w.rescue.unwrap().aboard(), route.len());
            }
        }
    }
}
