//! World truth. Only the simulation and the spectator may read it.
//!
//! Time advances through a discrete-event queue. Between events all motion is analytic
//! (committed constant-acceleration segments), so outcomes do not depend on frame rate
//! or warp. Events: per-body gravity steps and global sensor frames.

use crate::autopilot::{self, Avoidance};
use crate::celestial::System;
use crate::kinematics::{State, Trajectory, Vec2};
use crate::lightcone::{Front, retarded_state};
use crate::mind::{ContactId, Measurement, Observation, Perception, Source};
use crate::missile::{self, Payload, Phase, Seeker};
use crate::params::*;
use crate::rng::Rng;
use crate::scheduler::Scheduler;
use crate::sensors::{self, bearing_of};
use crate::units::AU;
use std::collections::BTreeMap;
#[path = "refinements.rs"]
mod refinements;
pub use refinements::{CombatEvent, CombatKind};
#[path = "calibration.rs"]
pub mod calibration;
#[path = "endgame.rs"]
pub mod endgame;
#[path = "weapon_fit.rs"]
pub mod weapon_fit;
use weapon_fit::BeamMode;
#[path = "point_defence.rs"]
pub mod point_defence;
#[path = "interceptor.rs"]
pub mod interceptor;
#[path = "controls.rs"]
pub mod controls;
#[path = "weapon_probability.rs"]
pub mod weapon_probability;
#[path = "jump.rs"]
pub mod jump;
#[path = "terrain.rs"]
pub mod terrain;
#[path = "events.rs"]
pub mod events;
#[path = "debrief.rs"]
pub mod debrief;
#[path = "rescue.rs"]
pub mod rescue;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactionId(pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Ship,
    Station,
    Probe,
    Missile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShipClass { Picket, Frigate, Destroyer, Cruiser, Battleship, Transport }
/// Offensive banks are fitted together so widening a salvo cannot silently
/// leave the magazine/launcher tables out of sync. Slots are SRM, then LRM.
#[derive(Clone,Copy,Debug)]
pub struct MissileFit {pub rounds:[u32;2],pub launchers:[u32;2]}
impl ShipClass {
    pub fn missile_fit(self)->MissileFit {
        let (rounds,launchers)=match self {
            Self::Picket=>([24,0],[1,0]),Self::Frigate=>([14,12],[1,1]),
            Self::Destroyer=>([24,21],[4,3]),Self::Cruiser=>([30,42],[6,6]),
            Self::Battleship=>([60,56],[12,8]),Self::Transport=>([0,0],[0,0]),
        };
        MissileFit {rounds,launchers}
    }
    pub const COMBAT:[Self;5]=[Self::Picket,Self::Frigate,Self::Destroyer,Self::Cruiser,Self::Battleship];
    pub fn has_jump_drive(self)->bool {matches!(self,Self::Destroyer|Self::Cruiser|Self::Battleship)}
    pub fn name(self)->&'static str {match self {Self::Picket=>"Picket",Self::Frigate=>"Frigate",Self::Destroyer=>"Destroyer",Self::Cruiser=>"Cruiser",Self::Battleship=>"Battleship",Self::Transport=>"Transport"}}
    pub fn designator(self)->&'static str {match self {Self::Picket=>"PK",Self::Frigate=>"FF",Self::Destroyer=>"DD",Self::Battleship=>"BB",Self::Cruiser=>"CA",Self::Transport=>"TR"}}
    pub fn scale(self)->f64 {match self {Self::Picket=>0.5,Self::Frigate|Self::Transport=>1.0,Self::Destroyer=>2.0,Self::Cruiser=>4.0,Self::Battleship=>8.0}}
    pub fn max_g(self)->f64 {match self {Self::Picket=>150.0,Self::Frigate=>120.0,Self::Destroyer=>100.0,Self::Cruiser=>70.0,Self::Battleship|Self::Transport=>50.0}}
    pub fn turn_seconds(self)->f64 {match self {Self::Picket=>5.0,Self::Frigate=>10.0,Self::Destroyer=>20.0,Self::Cruiser=>35.0,Self::Battleship=>60.0,Self::Transport=>30.0}}
    pub fn magazine(self)->[u32;2] {self.missile_fit().rounds}
    pub fn beam_power(self)->f64 {match self {Self::Picket=>0.0,Self::Frigate|Self::Transport=>1.0,Self::Destroyer|Self::Cruiser=>2.0,Self::Battleship=>4.0}}
    pub fn pd_lasers(self)->u8 {match self {Self::Picket|Self::Transport=>1,Self::Frigate=>2,Self::Destroyer=>4,Self::Cruiser=>6,Self::Battleship=>8}}
    pub fn interceptors(self)->u32 {match self {Self::Picket=>2,Self::Frigate=>40,Self::Destroyer=>80,Self::Cruiser=>80,Self::Battleship=>120,Self::Transport=>30}}
    pub fn launchers(self,payload:Payload)->u32 {if payload==Payload::Beam {0} else {self.missile_fit().launchers[payload.index()]}}
    pub fn sensor_rating(self)->f64 {match self {Self::Picket=>80.0,Self::Frigate|Self::Transport=>100.0,Self::Destroyer=>125.0,Self::Cruiser=>160.0,Self::Battleship=>200.0}}
    pub fn protection(self)->f64 {if self==Self::Battleship {12.0} else {self.scale()}}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterceptTarget {
    /// One of our contacts, steered by our track on it.
    Contact(ContactId),
    /// One of our own ships, known exactly.
    Own(BodyId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// Best-effort continuous curve through the body's flight-route points.
    Route,
    /// Hold station on a friendly. The flagship's wing stays ahead of the admiral and
    /// screens the nearest threat. Anyone else steps between the charge and a detected enemy.
    Follow { target: BodyId, offset: Vec2 },
    /// Match a sensor contact at a fixed one-light-second formation offset.
    Alongside { target: ContactId, offset: Vec2 },
    /// Circular orbit of `radius` km about celestial body `celestial`, in `sense`
    /// (+1 counter-clockwise, −1 clockwise).
    Orbit { celestial: usize, radius: f64, sense: f64 },
    /// Close on the target, match its velocity and hold station nearby.
    Intercept(InterceptTarget),
    /// Maximum-thrust encounter, then coast through without matching velocity.
    Flyby(InterceptTarget),
    KeepRange(InterceptTarget,f64),
    CombatRange(InterceptTarget,bool), // true: standoff; false: close
    Evade(InterceptTarget),
    /// Fly to a point in minimal time and stop there. The point is `offset` from
    /// celestial `frame` and moves with it.
    MoveTo { frame: usize, offset: Vec2 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AutopilotStatus {
    Manoeuvring,
    Closing { eta: f64, range: f64 },
    Holding,
    Passed,
    /// The target contact has no track (bearing only) or is gone; coasting.
    NoTrack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Autopilot {
    pub order: Order,
    pub status: AutopilotStatus,
}

#[derive(Clone, Debug)]
pub struct Body {
    pub beam_mode:BeamMode,
    pub beam_aim:weapon_fit::BeamAim,
    pub disrupted_until:f64,
    /// Cosmetic class title; the ship_class enum alone determines capabilities.
    pub display_class:Option<String>,
    pub withdrawing:bool,
    step_generation:u64,
    pub jump:Option<jump::JumpState>,
    pub jump_ready_at:f64,
    pub controls:controls::Controls,
    pub activity:crate::signature::Activity,
    pub ship_class: Option<ShipClass>,
    pub facing:f64,
    pub turn_target:f64,
    pub facing_at:f64,
    pub spinal_ready_at:f64,
    pub spinal_tracking:Option<Vec2>,
    pub damage:crate::damage::Damage,
    pub interceptor_battery:Option<interceptor::Battery>,
    pub interceptor:Option<interceptor::Interceptor>,
    pub point_defence: Option<point_defence::PointDefence>,
    pub has_screen: bool,
    pub baseline_emission_factor: f64,
    /// Extra signature multiplier for conspicuous, non-stealthy platforms.
    pub visibility_multiplier: f64,
    pub sensors: sensors::SensorSuite,
    pub probes: u32,
    /// Deception drones aboard.
    pub decoys: u32,
    /// A deception drone: a drive and an emitter that an observer cannot tell from the ship that released it.
    pub decoy: bool,
    /// End of the fixed burn. The probe is expended at this time if it has not already arrived.
    pub probe_burn_until: Option<f64>,
    /// Aim point on the launch ray. The probe is expended once it reaches this.
    probe_destination: Option<Vec2>,
    probe_ping_at: f64,
    pub thermal: crate::thermal::Thermal,
    launch_generation: u64,
    pub name: String,
    pub kind: BodyKind,
    pub faction: FactionId,
    pub trajectory: Trajectory,
    /// Manual thrust order, used when no autopilot order is active.
    pub commanded: Vec2,
    pub autopilot: Option<Autopilot>,
    pub route:Option<crate::route::FlightRoute>,
    /// Result of the last collision check.
    pub avoidance: Avoidance,
    /// Cap on autopilot thrust, km/s². Lower is quieter: drive emission scales with it.
    pub drive_limit: f64,
    /// Remaining missiles by payload, indexed by Payload::index().
    pub magazine: [u32; 2],
    /// Independent launcher cooldowns, indexed by payload.
    pub missile_ready_at: [f64; 2],
    pub missile_queued: [u32; 2],
    missile_queue_ready_at: [f64; 2],
    /// Present on missiles.
    pub missile: Option<MissileState>,
    /// Screen raised: incoming energy fills it before reaching the hull.
    pub screen_up: bool,
    /// Energy stored in the radiating field reservoir, J.
    /// Energy the hull has taken, J. The ship is lost at `HULL_INTEGRITY_J`.
    pub hull_j: f64,
    /// Started with weapons aboard: a combatant rather than, say, a transport.
    pub armed: bool,
    pub controllable: bool,
    pub beam_ready_at: f64,
    pub beam_target: Option<ContactId>,
    pub beam_auto: bool,
    beam_order: u64,
    /// Energy emitted by this ship's beam weapon, drawn from its capacitor.
    pub beam_emitted_j: f64,
    /// Own fire-control solution, not a report of a hit.
    pub last_beam: Option<(f64, Vec2, Vec2)>,
}

/// What a missile carries and knows. `target_body` is truth used only by the world to
/// resolve hits and physical sensing; guidance uses the contact and seeker.
#[derive(Clone, Copy, Debug)]
pub struct MissileState {
    pub payload: Payload,
    pub target: ContactId,
    pub launcher: BodyId,
    pub phase: Phase,
    /// Remaining delta-v, km/s.
    pub dv_left: f64,
    /// Remaining initial-burn delta-v, km/s.
    pub burn_left: f64,
    /// Launch bearing from received evidence, never target truth.
    pub search_heading: Vec2,
    pub active_seeker: bool,
    pub seeker: Option<Seeker>,
    pub local_fix: Option<sensors::SeekerFix>,
    pub last_guide: f64,
    /// Closest pass to the target so far, km (truth, for spending a missile that flew by).
    pub(crate) target_body: BodyId,
    /// Where it was launched, and its aim error per km flown (truth): the spread that
    /// makes long shots less accurate.
    pub(crate) launched_at: Vec2,
}

impl Body {
    /// A copy holding only the state at `t`. The committed history stays here and is not copied.
    pub(crate) fn snapshot(&mut self,t:f64,state:State,thrust:Vec2)->Body {
        let mut brief=Trajectory::new(t,state);
        brief.set_thrust(t,thrust).unwrap();
        let history=std::mem::replace(&mut self.trajectory,brief);
        let snapshot=self.clone();
        self.trajectory=history;
        snapshot
    }
    pub fn emissivity_factors(&self,t:f64)->sensors::EmissivityFactors {
        let flash = |at| crate::signature::Activity::flash(at, t);
        let size=if self.kind==BodyKind::Station {20.0} else {match self.ship_class {Some(class)=>7.0*class.scale().cbrt(),_=>10.0}};
        let nominal=crate::units::G0*if self.ship_class==Some(ShipClass::Transport) {50.0} else {SHIP_MAX_ACCEL_G.value};
        sensors::EmissivityFactors {
            visibility_multiplier:self.visibility_multiplier,
            thrust_percent:100.0*self.trajectory.thrust_at(t).unwrap_or(Vec2::ZERO).length()/nominal,
            heat_fraction: self.thermal.heat_fraction(),
            dumping: self.thermal.dumping,
            size,stealth:100.0*(1.0-self.baseline_emission_factor.clamp(0.0,1.0)),
            ecm_on:self.ecm_strength()>0.0,
            silent: self.controls.emcon.is_some(),
            stationary: self.kind == BodyKind::Station,
            ping: flash(self.activity.ping_at),
            vent: flash(self.activity.vent_at),
            launch_residue: self.activity.residue(t),
            beam_glow: flash(self.last_beam.map(|(t,_,_)|t))
                .max(flash(self.point_defence.and_then(|p|p.last_shot.map(|(t,_,_)|t)))),
        }
    }
    pub fn emissivity_in_system(&self,t:f64,system:&System)->sensors::EmissivityFactors {
        let mut ef=self.emissivity_factors(t);
        if self.kind==BodyKind::Ship && self.thermal.heat_fraction()<0.25 && ef.thrust_percent<=1e-9
            && let Some(state)=self.trajectory.state_at(t)
            && system.stellar_visibility(state.pos,t,None)<=1e-6 {
            ef.visibility_multiplier*=0.5;
        }
        ef
    }
    pub fn installed_systems(&self)->[bool;crate::damage::System::COUNT] {
        use crate::damage::System as S;
        std::array::from_fn(|i|match S::ALL[i] {
            S::Passive=>self.sensors.passive,S::Active=>self.sensors.active,S::Direction=>self.sensors.direction_finding,
            S::Jump=>self.kind==BodyKind::Ship && self.ship_class.is_some_and(ShipClass::has_jump_drive),
            S::Screens=>self.has_screen,S::PdMissiles=>self.interceptor_battery.is_some(),S::PdLaser=>self.point_defence.is_some(),
            S::Beam=>self.armed && self.ship_class!=Some(ShipClass::Picket),
            S::Launcher=>self.armed && self.ship_class!=Some(ShipClass::Picket),S::SrmLauncher=>self.armed,S::Propulsion=>self.kind==BodyKind::Ship,
            _=>matches!(self.kind,BodyKind::Ship|BodyKind::Station),
        })
    }
    pub fn system_effectiveness(&self,system:crate::damage::System)->f64 {
        if matches!(self.kind,BodyKind::Missile|BodyKind::Probe) {return 1.0;}
        if !self.installed_systems()[system as usize] {return 0.0;}
        self.damage.effectiveness(system)
    }
    pub fn operating_effectiveness(&self,system:crate::damage::System)->f64 {
        if self.jump.is_some() && matches!(system,crate::damage::System::Propulsion|crate::damage::System::Screens|crate::damage::System::Beam|crate::damage::System::PdLaser) {return 0.0;}
        if matches!(self.kind,BodyKind::Missile|BodyKind::Probe) {return 1.0;}
        if !self.installed_systems()[system as usize] {return 0.0;}
        self.damage.operating_effectiveness(system)
    }
    pub fn advance_thermal(&mut self,t:f64) {
        self.thermal.field=self.thermal.field.min(self.operating_effectiveness(crate::damage::System::Screens));
        if t<=self.thermal.last_t {return;}
        use crate::damage::System as S;
        let power=if self.damage.lifeless() {0.0} else {self.system_effectiveness(S::Power)};

        let screen=self.operating_effectiveness(S::Screens);
        let start=self.thermal.last_t;
        let first=self.trajectory.segments().partition_point(|seg|seg.t0<=start).saturating_sub(1);
        let intervals:Vec<_>=self.trajectory.segments().iter().enumerate().skip(first).take_while(|(_,seg)|seg.t0<t).filter_map(|(i,seg)| {
            let end=self.trajectory.segments().get(i+1).map_or(t,|next|next.t0).min(t);
            if end>start.max(seg.t0) {Some((end,seg.thrust.length()))} else {None}
        }).collect();
        for (end,thrust) in intervals {
            let heat=if self.kind==BodyKind::Ship {crate::thermal::Thermal::drive_power(thrust/self.heat_rated_accel())*self.thermal.capacity_scale} else {0.0};
            let jump_heat=if matches!(self.jump,Some(jump::JumpState::Spooling {..})) {jump::spool_power(self.thermal.capacity_scale)} else {0.0};
            // Running silent stores the heat that would normally escape, plus
            // a continuous load even on a coast. Include it in the heat gauge.
            let retained = if self.controls.emcon.is_some() {
                self.thermal.baseline_cooling() + self.thermal.heat_j / HULL_COOLING_S.value
                    + SHIP_HEAT_LIMIT_J * self.thermal.capacity_scale * crate::signature::SILENT_HEAT_PER_S
            } else { 0. };
            self.thermal.advance_with_drive(end,self.screen_up && screen>0.0,power,screen,heat+jump_heat+retained);
        }
        self.thermal.advance_scaled(t,self.screen_up && screen>0.0,power,screen);
    }
    pub fn sensor_rating(&self)->f64 {self.ship_class.map_or(100.0,|c|c.sensor_rating())}
    pub fn sensor_effectiveness(&self)->[f64;2] {
        [self.operating_effectiveness(crate::damage::System::Passive)*self.sensor_rating()/100.0,self.operating_effectiveness(crate::damage::System::Direction)]
    }
    /// Fraction of full design absorption capacity currently available.
    pub fn screen_available(&self)->f64 {
        if !self.has_screen || !self.screen_up {return 0.0;}
        let effectiveness=self.operating_effectiveness(crate::damage::System::Screens);
        if effectiveness<=0.0 {return 0.0;}
        self.thermal.field.min(effectiveness).clamp(0.0,1.0)
    }
    pub fn volley_size(&self,payload:Payload)->u32 {
        let fitted=self.ship_class.unwrap_or(ShipClass::Frigate).launchers(payload);
        let effect=self.operating_effectiveness(payload.launcher_system());
        if effect<=0.0 {0} else if effect<1.0 {fitted.div_ceil(2)} else {fitted}
    }
    pub fn heading_at(&self,t:f64)->Vec2 {
        let delta=sensors::wrap_angle(self.turn_target-self.facing);
        let limit=std::f64::consts::PI/self.ship_class.unwrap_or(ShipClass::Frigate).turn_seconds()*(t-self.facing_at).max(0.0);
        let angle=self.facing+delta.clamp(-limit,limit);
        Vec2::new(angle.cos(),angle.sin())
    }
    pub fn face_toward(&mut self,t:f64,direction:Vec2) {
        if direction.length()<1e-8 {return;}
        self.facing=bearing_of(self.heading_at(t));self.facing_at=t;self.turn_target=bearing_of(direction);
    }
    pub fn alive_at(&self, t: f64) -> bool {
        self.trajectory.end().is_none_or(|end|t<end) && self.trajectory.exists_at(t)
    }

    /// Thermal rating uses class-rated thrust, independent of damage/throttling.
    pub fn heat_rated_accel(&self)->f64 {
        crate::units::G0*self.ship_class.unwrap_or(ShipClass::Frigate).max_g()
    }
    pub fn max_accel(&self)->f64 {
        let physical=self.unheated_max_accel()*if self.kind==BodyKind::Ship {if self.thermal.dumping {0.0} else {self.thermal.thrust_factor()}} else {1.0};
        // Cruise policy also applies to avoidance and automatic evasion, which
        // otherwise bypass the navigation drive limit.
        if self.ship_class==Some(ShipClass::Transport) && !self.controls.transport_alerted {physical.min(25.0*crate::units::G0)} else {physical}
    }
    pub fn navigation_accel(&self) -> f64 {
        let limit = self.max_accel().min(self.drive_limit);
        if self.controls.emcon.is_some() { limit.min(crate::signature::SILENT_MAX_G * crate::units::G0) }
        else { limit }
    }
    pub fn unheated_max_accel(&self) -> f64 {
        self.operating_effectiveness(crate::damage::System::Propulsion)*crate::units::G0
            * match self.kind {
                BodyKind::Ship => self.damage.hull_thrust_factor()*if self.ship_class==Some(ShipClass::Transport) {50.0}
                    else {self.ship_class.unwrap_or(ShipClass::Frigate).max_g()},
                BodyKind::Station => 0.0,
                BodyKind::Probe => PROBE_MAX_ACCEL_G.value,
                BodyKind::Missile => if self.interceptor.is_some() {INTERCEPTOR_ACCEL_G.value} else {self.missile.map_or(MISSILE_MAX_ACCEL_G.value,|m|m.payload.acceleration_g())},
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderError {
    JumpUnavailable,
    JumpRecovering,
    JumpBusy,
    PowerOrHeat,
    Destroyed,
    NoTrack,
    InvalidTarget,
    EmptyMagazine,
    LauncherRecharging,
    BeamRecharging,
    Unarmed,
}

/// How a body came to an end. Truth only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LossCause {
    Withdrawn,
    Surrendered,
    /// Hit the surface of a celestial body (index into `System::bodies`).
    Impact(usize),
    /// Killed by a missile's payload.
    Missile { payload: Payload, missile: BodyId },
    ShipBeam { shooter: BodyId },
    PointDefence { shooter: BodyId },
    Interceptor { missile:BodyId },
    /// A missile that fired, detonated or missed and is spent.
    Expended,
}

/// A payload landing on a body. Truth only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub body: BodyId,
    pub t: f64,
    pub payload: Payload,
    /// Source body: a missile, or the firing ship for a direct beam.
    pub missile: BodyId,
    /// Energy delivered, and how much of it the screen stored, J.
    pub energy_j: f64,
    pub screened_j: f64,
    pub hull_damage:f64,
    pub armour_damage:f64,
    pub system_hit:Option<crate::damage::System>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loss {
    pub body: BodyId,
    pub t: f64,
    pub cause: LossCause,
}

/// A sensor installation known from the scenario briefing.
#[derive(Clone,Debug)]
pub struct SensorSite {
    /// Public installation location from the scenario briefing, not live telemetry.
    pub pos:Vec2,
    pub sensors:sensors::SensorSuite,
}

/// How a botted ship fights the objective. Escort stays [`Stance::Intercept`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    /// Hunt the objective and fight whatever blocks the route.
    Intercept,
    /// Defenders hold the prize and leave it only when a ship closes in.
    Screen,
    /// Stay dark, run for the objective, and fight only when caught.
    Evade,
    /// Close and fight. Defenders keep the helm order they were given.
    Battle,
}

/// A scenario goal known to every side: `protect` must reach the region.
#[derive(Clone, Debug)]
pub struct Objective {
    pub sensor_site:Option<SensorSite>,
    pub name: String,
    /// Fixed in the system frame, km.
    pub center: Vec2,
    pub radius: f64,
    pub protect: BodyId,
    /// The flagship. Its loss loses the scenario unless a different `protect` ship is still alive, or a scored withdrawal applies.
    pub player:Option<BodyId>,
    /// When set, defeating this body (destruction, surrender or withdrawal) wins. A `protect` ship that is
    /// not the flagship still wins by arriving and loses by being lost.
    pub defeat: Option<BodyId>,
    /// When set, destroying this body wins for the attacker. Arrival is not terminal.
    pub prize: Option<BodyId>,
    /// When set, the side that loses its last armed ship loses. Arrival is not terminal.
    pub wipe: bool,
    /// The side trying to get `protect` there.
    pub defender: FactionId,
    /// The side trying to stop it.
    pub attacker: FactionId,
    pub stance: Stance,
    /// A withdrawal or surrender of `defeat` does not decide. Destruction still does.
    pub withdrawal_continues: bool,
    /// Destroying `prize` is not terminal. The player wins by withdrawing afterward.
    pub extract: bool,
    /// `defeat` reaching `center` wins for the attacker.
    pub escape_at_center: bool,
    /// Absolute simulation time by which `defeat` must reach `center`. The defender wins if it passes.
    pub escape_by: Option<f64>,
    /// The player's own withdrawal wins for the player's faction.
    pub disengage_wins: bool,
    /// An extract prize has already been destroyed.
    pub prize_taken: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub winner: FactionId,
    pub t: f64,
    pub reason: String,
}

/// Something a faction has noticed that deserves the player's attention. Raised only
/// from that faction's received information.
#[derive(Clone, Debug, PartialEq)]
pub enum AlertKind {
    ContactLost(ContactId),
    NewContact(ContactId),
    ShipLost(BodyId),
    CollisionWarning(BodyId),
    CollisionUnavoidable(BodyId),
    OrderComplete(BodyId),
    /// One of our ships reported a hit and survived.
    Hit(BodyId),
    LaunchCancelled(BodyId),
    GameOver,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub t: f64,
    /// `None`: for everyone.
    pub faction: Option<FactionId>,
    pub kind: AlertKind,
}

/// Initial conditions for a body at `t = 0`.
pub struct BodySpec {
    pub name: String,
    pub kind: BodyKind,
    pub faction: FactionId,
    pub state: State,
    /// Thrust held through the prehistory and onward, km/s².
    pub thrust: Vec2,
    /// Initial magazine depth for each missile payload.
    pub magazine: u32,
}

#[derive(Clone, Copy, Debug)]
enum Event {
    JumpDepart(BodyId,f64),
    JumpArrive(BodyId,f64),
    InterceptorGuide(BodyId),
    PointDefence(BodyId),
    PointDefencePulse(point_defence::Pulse),
    TacticalFrame,
    BeamControl(BodyId, u64),
    Step(BodyId,u64),
    SensorFrame,
    MissileGuide(BodyId),
    QueuedLaunch(BodyId, ContactId, Payload, u64, u32),
    /// A laser missile's beam, resolved when its light reaches the target.
    Beam(Beam),
    /// A mid-mission event, by its index in the script.
    Scripted(usize),
}

/// Main beams lose effective coupling smoothly between 6 and 10 light-seconds.
/// Spinal mounts use their own footprint and range envelope.
pub fn beam_range_factor(range_km:f64)->f64 {
    let x=((range_km/crate::units::LIGHT_SECOND-6.0)/4.0).clamp(0.0,1.0);
    1.0-x*x*(3.0-2.0*x)
}

/// Fire-control prediction from the shooter's received track, before screens or armour.
#[derive(Clone, Copy, Debug)]
pub struct BeamSolution {
    pub range_km:f64,
    pub flight_s:f64,
    pub aim_sigma_km:f64,
    pub spot_km:f64,
    pub expected_j:f64,
    pub coupled_fraction:f64,
    pub worth_firing:bool,
}

#[derive(Clone, Copy, Debug)]
struct Beam {
    /// The aim the shooter held when the pulse left. It cannot change in flight.
    aim:weapon_fit::BeamAim,
    interference:bool,
    coherence:f64,
    missile: BodyId,
    target: BodyId,
    front: Front,
    direction: Vec2,
    /// None for the pre-existing missile laser model.
    ship_energy_j: f64,
    spinal:bool,
}

#[derive(Clone, Debug)]
struct Ping {
    search_heading:Option<Vec2>,
    power_w: f64,
    emitter: BodyId,
    /// Signature at emission; later thrust/sensor changes cannot recall this light.
    signature_w: f64,
    front: Front,
    pending: Vec<BodyId>,
}

#[derive(Clone, Debug)]
struct Echo {
    target:BodyId,
    power_w: f64,
    emitter: BodyId,
    front: Front,
    out_km: f64,
}

#[derive(Clone, Debug)]
struct Relay {
    faction: FactionId,
    front: Front,
    obs: Observation,
}

/// Where bodies are at the end of the window an arrival search covers, worked out once each.
/// Valid only while no trajectory changes: `clear` it after anything that can move or end a body.
pub(crate) struct Present {
    t: f64,
    slots: Vec<Option<Option<(f64, State)>>>,
}

impl Present {
    pub(crate) fn new(t: f64) -> Self {
        Self { t, slots: Vec::new() }
    }
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
    }
    /// True only where `front.arrival(trajectory, _, t)` returns `None` at its first test: the front
    /// is still short of a body that never jumped. Anything else is left to the full search.
    pub(crate) fn short(&mut self, bodies: &[Body], id: BodyId, front: &Front) -> bool {
        if self.slots.len() < bodies.len() {
            self.slots.resize(bodies.len(), None);
        }
        let t = self.t;
        let slot = self.slots[id.0 as usize].get_or_insert_with(|| {
            let traj = &bodies[id.0 as usize].trajectory;
            if !traj.jump_gaps().is_empty() {
                return None;
            }
            let hi = traj.end().map_or(t, |e| e.min(t));
            traj.state_at(hi).map(|s| (hi, s))
        });
        slot.is_some_and(|(hi, s)| front.short_of(s, hi))
    }
}

pub struct World {
    profile:Option<SimulationProfile>,
    pub probes_enabled:bool,
    /// Some missions are flown entirely in normal space.
    pub jumps_enabled:bool,
    interceptor_solutions:BTreeMap<(BodyId,BodyId),sensors::SeekerFix>,
    probability_flights:BTreeMap<BodyId,weapon_probability::Flight>,
    refinement: refinements::Refinements,
    time: f64,
    pub system: System,
    /// Mid-mission events, in the order they were scheduled.
    pub script: Vec<events::Timed>,
    /// Off for a scenario that should run with nothing arranged.
    pub events_enabled: bool,
    notices: BTreeMap<FactionId, Vec<(f64, String)>>,
    /// Decoy releases: ship, decoy, time. Light that left the ship earlier still belongs to its old track.
    releases: Vec<(BodyId, BodyId, f64)>,
    pending_notices: Vec<(FactionId, Front, String)>,
    /// Debris fields and flares. Public knowledge, like the ephemeris.
    pub terrain: terrain::Terrain,
    pub bodies: Vec<Body>,
    pub losses: Vec<Loss>,
    pub hits: Vec<Hit>,
    pub objective: Option<Objective>,
    pub(crate) rescue: Option<rescue::Rescue>,
    pub outcome: Option<Outcome>,
    outcome_exit:Option<BodyId>,
    pub alerts: Vec<Alert>,
    scheduler: Scheduler<Event>,
    last_step: Vec<f64>,
    last_frame: f64,
    pings: Vec<Ping>,
    /// Emitted pulses for the owning faction's round-trip range display.
    pub ping_emissions: Vec<(BodyId, Front)>,
    pub(crate) hidden_ping_circles: std::collections::BTreeSet<(BodyId,u64)>,
    echoes: Vec<Echo>,
    relays: Vec<Relay>,
    perceptions: BTreeMap<FactionId, Perception>,
    /// Range fixes this hull measured itself. The flagship picture is a round trip
    /// behind, and a beam spot at a few light-seconds is a tenth of a kilometre.
    local_pictures: BTreeMap<BodyId, Perception>,
    /// Established gameplay assumption: reports uniquely associate with a source.
    /// Position and velocity remain uncertain; association does not expose truth.
    association: BTreeMap<(FactionId, BodyId), ContactId>,
    reverse_association:BTreeMap<(FactionId,ContactId),BodyId>,
    /// Debrief bookkeeping, never read by the simulation: when each side's command first
    /// received any report of a platform, and a resolved one.
    sightings: BTreeMap<(FactionId, BodyId), f64>,
    fixes: BTreeMap<(FactionId, BodyId), f64>,
    rng: Rng,
}


/// Pings older than this radius are discarded.
const MAX_FRONT_RADIUS_KM: f64 = 100.0 * AU;

/// Formation heading walks onto a new bearing at this rate. A right angle takes three minutes.
const SCREEN_SLEW_RAD_PER_S: f64 = std::f64::consts::PI / 360.0;
/// Depth changes ease on this time constant, so a stretch is not a lunge.
const SCREEN_DEPTH_TAU_S: f64 = 180.0;

/// Walk `current` toward `desired` without jumping the formation onto the new bearing.
fn ease_screen_offset(current: Vec2, desired: Vec2, dt: f64) -> Vec2 {
    if dt <= 0.0 || (desired - current).length() < 1.0 { return current; }
    let cur_len = current.length();
    let des_len = desired.length();
    if cur_len < 1.0 || des_len < 1.0 { return if dt > 0.0 { desired } else { current }; }
    let turn = sensors::wrap_angle(desired.y.atan2(desired.x) - current.y.atan2(current.x));
    let applied = turn.clamp(-SCREEN_SLEW_RAD_PER_S * dt, SCREEN_SLEW_RAD_PER_S * dt);
    let alpha = 1.0 - (-dt / SCREEN_DEPTH_TAU_S).exp();
    let len = cur_len * (des_len / cur_len).powf(alpha);
    let ang = current.y.atan2(current.x) + applied;
    Vec2::new(ang.cos(), ang.sin()) * len
}

/// Stations ahead of a flagship. `wing_scales` is largest-first and grouped by class.
/// The flagship is the origin, so the largest hull stays at the rear.
pub(crate) fn formation_offsets(facing: Vec2, wing_scales: &[f64]) -> Vec<Vec2> {
    let facing = if facing.length() > 1e-9 { facing.normalized() } else { Vec2::new(1.0, 0.0) };
    let side = Vec2::new(-facing.y, facing.x);
    let spacing = 0.045 * AU;
    let mut offsets = Vec::with_capacity(wing_scales.len());
    let mut row = 1.0;
    let mut i = 0;
    while i < wing_scales.len() {
        let scale = wing_scales[i];
        let mut j = i + 1;
        while j < wing_scales.len() && (wing_scales[j] - scale).abs() < 1e-9 { j += 1; }
        let width = (j - i) as f64 - 1.0;
        for k in 0..(j - i) {
            offsets.push(facing * (row * spacing) + side * ((k as f64 - width / 2.0) * spacing));
        }
        row += 1.0;
        i = j;
    }
    offsets
}

impl World {
    /// Build a world at `t = 0` whose bodies have `history_s` of prior ballistic motion,
    /// so light they emitted before the scenario starts is already in flight.
    pub fn new(system: System, specs: Vec<BodySpec>, history_s: f64, seed: u64) -> Self {
        let bodies: Vec<Body> = specs
            .into_iter()
            .map(|spec| {
                let trajectory = ballistic_history(&system, spec.state, spec.thrust, history_s);
                Body {beam_aim:weapon_fit::BeamAim::Hull,beam_mode:BeamMode::Damage,disrupted_until:0.0,display_class:None,withdrawing:false,
                    jump:None,jump_ready_at:0.0,step_generation:0,
                    controls:controls::Controls::default(),activity:Default::default(),
                    ship_class: (spec.kind==BodyKind::Ship).then_some(ShipClass::Frigate),
                    facing:0.0,turn_target:0.0,facing_at:0.0,spinal_ready_at:0.0,spinal_tracking:None,
                    interceptor_battery:None,interceptor:None,
                    point_defence: None,
                    has_screen: spec.kind==BodyKind::Ship,
                    baseline_emission_factor: if spec.kind==BodyKind::Station {STATION_EMISSION_FACTOR.value} else {1.0},
                    visibility_multiplier:1.0,
                    sensors: match spec.kind {
                        BodyKind::Missile=>sensors::SensorSuite::MISSILE,
                        BodyKind::Station=>sensors::SensorSuite {passive:false,active:false,direction_finding:true},
                        _=>sensors::SensorSuite::FULL,
                    },
                    decoys:0,decoy:false,
                    probes: if spec.kind==BodyKind::Ship && spec.magazine>0 { PROBE_INVENTORY.value as u32 } else { 0 },
                    probe_burn_until: None,
                    probe_destination: None,
                    probe_ping_at: 0.0,
                    damage:crate::damage::Damage::default(),
                    thermal: crate::thermal::Thermal { capacitor_j: if spec.kind==BodyKind::Station {0.0} else {BEAM_CAPACITOR_J.value}, ..Default::default() },
                    launch_generation: 0,
                    name: spec.name,
                    kind: spec.kind,
                    faction: spec.faction,
                    trajectory,
                    commanded: spec.thrust,
                    autopilot: None,
            route:None,
                    avoidance: Avoidance { thrust: spec.thrust, active: false, impossible: false },
                    drive_limit: f64::INFINITY,
                    armed: spec.magazine > 0,
                    controllable: spec.kind == BodyKind::Ship,
                    beam_ready_at: 0.0,
                    beam_target: None,
                    beam_auto: false,
                    beam_order: 0,
                    beam_emitted_j: 0.0,
                    last_beam: None,
                    magazine: [spec.magazine; 2],
                    missile_ready_at: [0.0; 2],
                    missile_queued: [0; 2],
                    missile_queue_ready_at: [0.0; 2],
                    missile: None,
                    screen_up: false,

                    hull_j: 0.0,
                }
            })
            .collect();
        let mut scheduler = Scheduler::default();
        for i in 0..bodies.len() {
            scheduler.schedule(0.0, Event::Step(BodyId(i as u32),0));
        }
        scheduler.schedule(0.0, Event::SensorFrame);
        scheduler.schedule(0.0, Event::TacticalFrame);
        let perceptions = bodies.iter().map(|b| (b.faction, Perception::new(b.faction))).collect();
        let mut world = Self {
            profile:std::env::var_os("LUMINAL_PROFILE").map(|_|SimulationProfile::default()),
            probes_enabled:true,
            jumps_enabled:true,
            interceptor_solutions:BTreeMap::new(),
            probability_flights:BTreeMap::new(),
            refinement: refinements::Refinements::with_seed(seed),
            time: 0.0,
            script: vec![], events_enabled: true, notices: BTreeMap::new(), pending_notices: vec![], releases: vec![],
            terrain: terrain::Terrain::generate(&system, seed),
            system,
            last_step: vec![0.0; bodies.len()],
            bodies,
            losses: vec![],
            hits: vec![],
            objective: None,
            rescue: None,
            outcome: None,outcome_exit:None,
            alerts: vec![],
            scheduler,
            last_frame: -SENSOR_FRAME_S.value,
            pings: vec![],
            ping_emissions: vec![],
            hidden_ping_circles: Default::default(),
            echoes: vec![],
            relays: vec![],
            perceptions,
            local_pictures: BTreeMap::new(),
            association: BTreeMap::new(),
            reverse_association:BTreeMap::new(),
            sightings: BTreeMap::new(),
            fixes: BTreeMap::new(),
            rng: Rng::stream(seed, 1),
        };
        world.advance_to(0.0);
        world
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    pub fn body(&self, id: BodyId) -> Option<&Body> {
        self.bodies.get(id.0 as usize)
    }

    /// Assign presentation identity during scenario setup. Does not use RNG or
    /// alter the mechanical class, loadout, faction, trajectory or control state.
    pub fn set_platform_identity(&mut self,id:BodyId,name:String,class_title:String) {
        let Some(body)=self.bodies.get_mut(id.0 as usize).filter(|b|matches!(b.kind,BodyKind::Ship|BodyKind::Station)) else {return;};
        body.name=name.clone();body.display_class=Some(class_title.clone());
        self.rename_telemetry(id,&name,&class_title);
    }

    pub fn perception(&self, f: FactionId) -> Option<&Perception> {
        self.perceptions.get(&f)
    }

    /// Which body a faction's contact really is. Spectator use only.
    pub fn contact_truth(&self, f: FactionId) -> BTreeMap<ContactId, BodyId> {
        self.association.iter().filter(|((ff, _), _)| *ff == f).map(|((_, b), c)| (*c, *b)).collect()
    }
    pub(crate) fn body_for_contact(&self,f:FactionId,c:ContactId)->Option<BodyId> {
        self.reverse_association.get(&(f,c)).copied()
    }

    /// One assigned command ship; destruction never transfers player command.
    pub fn decider(&self, f: FactionId, t: f64) -> Option<BodyId> {
        // The lowest-numbered armed command ship, else the lowest-numbered command ship.
        // Ships sit ahead of the rounds they launch, so the scan ends at the first armed one.
        let mut unarmed=None;
        let mut chosen=None;
        for (i,b) in self.bodies.iter().enumerate() {
            if b.faction != f || b.kind != BodyKind::Ship || !b.controllable {continue;}
            if b.armed {chosen=Some((i,b));break;}
            if unarmed.is_none() {unarmed=Some((i,b));}
        }
        chosen.or(unarmed)
            .filter(|(_,b)| b.alive_at(t) || (b.trajectory.end().is_none() && matches!(b.jump,Some(jump::JumpState::Transit {..}))))
            .map(|(i, _)| BodyId(i as u32))
    }

    /// Manual thrust from now on. Cancels any autopilot order; collision avoidance
    /// still applies.
    pub fn set_heat_dump(&mut self,id:BodyId,enabled:bool)->Result<(),OrderError> {
        self.ensure_not_jumping(id)?;
        let t=self.time;
        let b=self.live_body_mut(id)?;
        if b.kind!=BodyKind::Ship {return Err(OrderError::InvalidTarget);}
        if b.damage.lifeless() {return Err(OrderError::PowerOrHeat);}
        b.advance_thermal(t);
        if enabled && b.controls.emcon.is_some() { self.set_emcon(id, false)?; }
        let b = &mut self.bodies[id.0 as usize];
        b.thermal.dumping=enabled;
        self.guide(id);
        self.snapshot_platform(id,t);
        Ok(())
    }

    pub fn set_thrust(&mut self, id: BodyId, thrust: Vec2) -> Result<(), OrderError> {
        self.ensure_not_jumping(id)?;
        let b = self.live_body_mut(id)?;
        b.commanded = thrust;
        b.autopilot = None;
        self.guide(id);
        self.snapshot_platform(id,self.time);
        Ok(())
    }

    /// Settle into a convenient circular orbit about a celestial body.
    pub fn set_orbit(&mut self, id: BodyId, celestial: usize) -> Result<(), OrderError> {
        self.ensure_not_jumping(id)?;
        let t = self.time;
        if celestial >= self.system.bodies.len() {
            return Err(OrderError::InvalidTarget);
        }
        let c = self.system.state(celestial, t);
        let s = self.live_body_mut(id)?.trajectory.state_at(t).unwrap();
        let rel = s.pos - c.pos;
        let radius = autopilot::convenient_orbit_radius(&self.system, celestial, rel.length());
        let sense = autopilot::orbit_sense(rel, s.vel - c.vel);
        let order = Order::Orbit { celestial, radius, sense };
        self.live_body_mut(id)?.autopilot = Some(Autopilot { order, status: AutopilotStatus::Manoeuvring });
        self.guide(id);
        Ok(())
    }

    /// Close on a target and hold station near it.
    pub fn set_intercept(&mut self, id: BodyId, target: InterceptTarget) -> Result<(), OrderError> {
        self.set_ship_approach(id, target, true)
    }

    pub fn set_follow(&mut self,id:BodyId,target:BodyId)->Result<(),OrderError> {
        self.ensure_not_jumping(id)?;
        let faction=self.live_body_mut(id)?.faction;
        if id==target || !self.body(target).is_some_and(|b|b.faction==faction && b.alive_at(self.time) && b.kind!=BodyKind::Missile) {
            return Err(OrderError::InvalidTarget);
        }
        let own=self.state(id,self.time).ok_or(OrderError::Destroyed)?;
        let known=self.known_body(faction,target).ok_or(OrderError::NoTrack)?;
        let other=known.trajectory.state_at(self.time).ok_or(OrderError::NoTrack)?;
        let heading=if other.vel.length()>0.01 {other.vel.normalized()} else {
            let burn=known.trajectory.thrust_at(self.time).unwrap_or(Vec2::ZERO);
            if burn.length()>1e-9 {burn.normalized()} else {Vec2::new(0.0,1.0)}
        };
        let mut side=Vec2::new(-heading.y,heading.x);
        if (own.pos-other.pos).dot(side)<0.0 {side = -side;}
        let body=self.live_body_mut(id)?;
        body.drive_limit=f64::INFINITY;
        body.autopilot=Some(Autopilot {order:Order::Follow {target,offset:side*crate::units::LIGHT_SECOND},status:AutopilotStatus::Manoeuvring});
        self.guide(id);
        Ok(())
    }

    /// Hold station on a friendly. On the flagship, `offset` is only the opening slot:
    /// guidance keeps that wing ahead of the admiral.
    pub fn set_station(&mut self,id:BodyId,target:BodyId,offset:Vec2)->Result<(),OrderError> {
        self.ensure_not_jumping(id)?;
        let faction=self.live_body_mut(id)?.faction;
        if id==target || !self.body(target).is_some_and(|b|b.faction==faction && b.alive_at(self.time) && b.kind!=BodyKind::Missile) {
            return Err(OrderError::InvalidTarget);
        }
        let _=self.known_body(faction,target).ok_or(OrderError::NoTrack)?;
        self.live_body_mut(id)?.autopilot=Some(Autopilot {order:Order::Follow {target,offset},status:AutopilotStatus::Manoeuvring});
        // A fresh station is the start of the walk, not an excuse to jump across the gap since the last slew.
        self.refinement.screen_slew.insert(id, self.time);
        self.guide(id);
        Ok(())
    }

    /// Nearest localized hostile ship in the platform's delivered picture, as a
    /// vector from `from`. Unranged bearings cannot establish which enemy is closest.
    /// Resolved missiles, probes and stations do not count.
    fn nearest_hostile_delta(&self,id:BodyId,from:Vec2)->Option<Vec2> {
        let faction=self.body(id)?.faction;
        self.received_picture(id)?.contacts.values()
            .filter(|c|self.time-c.last_received_at()<TRACK_STALE_S.value
                && !self.refinement.retired_contacts.contains(&(faction,c.id)))
            .filter(|c|!c.resolved || self.body_for_contact(faction,c.id)
                .is_some_and(|other|self.bodies[other.0 as usize].kind==BodyKind::Ship))
            .filter_map(|c|c.estimate(self.time,&self.system).map(|tr|tr.pos()-from))
            .filter(|delta|delta.length()>1e-6)
            .min_by(|a,b|a.length().total_cmp(&b.length()))
    }

    /// Direction of the freshest bearing-only hostile. A fix with range is handled
    /// by [`Self::nearest_hostile_delta`]; this is the line to dress on until range exists.
    fn freshest_hostile_bearing(&self,id:BodyId)->Option<Vec2> {
        let faction=self.body(id)?.faction;
        let mut best:Option<(f64,f64,f64)>=None;
        for contact in self.received_picture(id)?.contacts.values() {
            if self.time-contact.last_received_at()>=TRACK_STALE_S.value
                || self.refinement.retired_contacts.contains(&(faction,contact.id)) {continue;}
            if contact.resolved && !self.body_for_contact(faction,contact.id)
                .is_some_and(|other|self.bodies[other.0 as usize].kind==BodyKind::Ship) {continue;}
            if contact.estimate(self.time,&self.system).is_some() {continue;}
            let (bearing,sigma)=match contact.last.measurement {
                Measurement::Bearing {bearing,sigma}=>(bearing,sigma),
                Measurement::BearingRange {bearing,sigma_bearing,..}=>(bearing,sigma_bearing),
            };
            let rank=(contact.last.decider_received_at,-sigma);
            if best.is_none_or(|(at,neg_sigma,_)| rank>(at,neg_sigma)) {
                best=Some((contact.last.decider_received_at,-sigma,bearing));
            }
        }
        best.map(|(_,_,bearing)| Vec2::new(bearing.cos(),bearing.sin()))
    }

    /// Position between our charge and the nearest localized hostile contact.
    /// Unranged bearings cannot establish which enemy is closest. Resolved
    /// missiles, probes and stations do not pull an escort out of formation.
    fn escort_screen_offset(&self,id:BodyId,charge:Vec2)->Option<Vec2> {
        self.nearest_hostile_delta(id,charge)
            // Keep between the ships even if the enemy is already inside 10 LS.
            .map(|delta|delta.normalized()*(10.0*crate::units::LIGHT_SECOND).min(delta.length()*0.5))
    }

    /// Station the admiral's wing would hold if it were already dressed on the threat.
    /// A ranged hostile sets the axis and the depth. A bearing with no range only
    /// sets the axis, keeping the wing's present depth. Guidance walks the live
    /// order toward this station instead of jumping to it. An alongside order
    /// (about one light-second) only flips if it would sit astern.
    fn screen_station(&self,id:BodyId,flagship:BodyId,stored:Vec2,flagship_state:State)->Vec2 {
        let threat=self.nearest_hostile_delta(id,flagship_state.pos);
        let forward=threat.as_ref().map(|delta|delta.normalized())
            .or_else(||self.freshest_hostile_bearing(id))
            .or_else(||(flagship_state.vel.length()>1.0).then(||flagship_state.vel.normalized()));
        let Some(forward)=forward else {return stored;};
        let ls=crate::units::LIGHT_SECOND;
        if stored.length()<=5.0*ls {
            let ahead=stored.dot(forward);
            return if ahead<0.0 {stored-forward*(2.0*ahead)} else {stored};
        }
        let t=self.time;
        let faction=self.bodies[id.0 as usize].faction;
        let mut ranked:Vec<(BodyId,f64)>=self.bodies.iter().enumerate().filter_map(|(i,b)| {
            let wing=BodyId(i as u32);
            let on_wing=matches!(b.autopilot.map(|ap|ap.order),Some(Order::Follow {target,offset})
                if target==flagship && offset.length()>5.0*ls);
            (wing!=flagship && b.faction==faction && b.kind==BodyKind::Ship && b.armed && b.alive_at(t) && on_wing)
                .then_some((wing,b.ship_class.map(|c|c.scale()).unwrap_or(1.0)))
        }).collect();
        ranked.sort_by(|a,b| b.1.total_cmp(&a.1).then(a.0.0.cmp(&b.0.0)));
        let Some(index)=ranked.iter().position(|(wing,_)|*wing==id) else {
            return self.keep_ahead(stored,forward,threat);
        };
        let scales:Vec<f64>=ranked.iter().map(|(_,scale)|*scale).collect();
        let slots=formation_offsets(forward,&scales);
        let mut offset=slots[index];
        if let Some(delta)=threat {
            let dist=delta.length();
            let current_van=slots.iter().map(|slot|slot.dot(forward)).fold(0.0_f64,f64::max).max(1e-9);
            let cap=(1.5*AU).min(dist*0.85);
            if cap>current_van {
                let van=(dist*0.35).clamp(current_van,cap);
                let ahead=offset.dot(forward)*van/current_van;
                let lateral=offset-forward*offset.dot(forward);
                offset=forward*ahead+lateral;
            }
            let ahead=offset.dot(forward);
            if dist<ahead+0.25*AU {
                let min_ahead=(2.0*ls).min(dist*0.5).max(0.5*ls).min(dist*0.85);
                let max_ahead=(dist-2.0*ls).max(min_ahead).min(dist*0.9);
                let block=(0.55*dist).clamp(min_ahead,max_ahead);
                let share=(slots[index].dot(forward)/current_van).clamp(0.0,1.0);
                let compressed=min_ahead.min(block)+(block-min_ahead.min(block))*share;
                let mut lateral=offset-forward*ahead;
                let lat=lateral.length();
                if lat>0.03*AU {lateral=lateral*(0.03*AU/lat);}
                offset=forward*compressed+lateral;
            }
        } else {
            // No range yet: wheel onto the bearing at the depth the wing already holds.
            let shape_van=slots.iter().map(|slot|slot.length()).fold(0.0_f64,f64::max).max(1e-9);
            let held=ranked.iter().filter_map(|(wing,_)| match self.bodies[wing.0 as usize].autopilot.map(|ap|ap.order) {
                Some(Order::Follow {offset,..})=>Some(offset.length()),
                _=>None,
            }).fold(0.0_f64,f64::max);
            if held>shape_van {offset=slots[index]*(held/shape_van);}
        }
        self.keep_ahead(offset,forward,threat)
    }

    /// The ordered station stays in front of the admiral and short of a known enemy.
    fn keep_ahead(&self,offset:Vec2,forward:Vec2,threat:Option<Vec2>)->Vec2 {
        let ls=crate::units::LIGHT_SECOND;
        let ahead=offset.dot(forward);
        let mut floor=0.02*AU;
        let mut ceiling=f64::INFINITY;
        if let Some(delta)=threat {
            let dist=delta.length();
            ceiling=(dist-2.0*ls).max(0.5*ls).min(dist*0.9);
            floor=floor.min(ceiling);
        }
        if ahead<floor {offset+forward*(floor-ahead)}
        else if ahead>ceiling {forward*ceiling+(offset-forward*ahead)}
        else {offset}
    }

    pub fn set_alongside(&mut self,id:BodyId,target:InterceptTarget)->Result<(),OrderError> {
        self.ensure_not_jumping(id)?;
        let InterceptTarget::Contact(contact)=target else {
            let InterceptTarget::Own(other)=target else {unreachable!()};
            return self.set_follow(id,other);
        };
        self.live_body_mut(id)?;
        let tr=self.received_picture(id).and_then(|p|p.contacts.get(&contact))
            .and_then(|c|c.estimate(self.time,&self.system)).ok_or(OrderError::NoTrack)?.at(self.time,&self.system);
        let own=self.state(id,self.time).ok_or(OrderError::Destroyed)?;
        let heading=if tr.vel().length()>0.01 {tr.vel().normalized()} else {Vec2::new(0.0,1.0)};
        let mut side=Vec2::new(-heading.y,heading.x);
        if (own.pos-tr.pos()).dot(side)<0.0 {side = -side;}
        let body=self.live_body_mut(id)?;
        body.drive_limit=f64::INFINITY;
        body.autopilot=Some(Autopilot {order:Order::Alongside {target:contact,offset:side*crate::units::LIGHT_SECOND},status:AutopilotStatus::Manoeuvring});
        self.guide(id);Ok(())
    }

    pub fn set_flyby(&mut self, id: BodyId, target: InterceptTarget) -> Result<(), OrderError> {
        self.set_ship_approach(id, target, false)
    }

    pub fn set_combat_range(&mut self,id:BodyId,target:InterceptTarget,standoff:bool)->Result<(),OrderError> {
        let b=self.live_body_mut(id)?;
        let range=autopilot::combat_range(standoff,b.magazine[Payload::Nuclear.index()]>0);
        self.set_tactical_range(id,target,Some(range))?;
        self.bodies[id.0 as usize].autopilot.as_mut().unwrap().order=Order::CombatRange(target,standoff);
        self.guide(id);
        self.snapshot_platform(id,self.time);
        Ok(())
    }

    pub fn set_tactical_range(&mut self,id:BodyId,target:InterceptTarget,range:Option<f64>)->Result<(),OrderError> {
        self.ensure_not_jumping(id)?;
        let faction=self.live_body_mut(id)?.faction;
        if range.is_some_and(|r|!r.is_finite() || r<0.0) {return Err(OrderError::InvalidTarget);}
        let valid=match target {
            InterceptTarget::Contact(c)=>self.perceptions.get(&faction).is_some_and(|p|p.contacts.contains_key(&c)),
            InterceptTarget::Own(other)=>other!=id && self.body(other).is_some_and(|b|b.faction==faction && b.alive_at(self.time)),
        };
        if !valid {return Err(OrderError::InvalidTarget);}
        let order=range.map_or(Order::Evade(target),|r|Order::KeepRange(target,r));
        if range.is_none() {self.live_body_mut(id)?.drive_limit=f64::INFINITY;}
        self.live_body_mut(id)?.autopilot=Some(Autopilot {order,status:AutopilotStatus::Manoeuvring});
        self.guide(id);Ok(())
    }

    fn set_ship_approach(&mut self, id: BodyId, target: InterceptTarget, match_velocity: bool) -> Result<(), OrderError> {
        self.ensure_not_jumping(id)?;
        let t = self.time;
        let faction = self.live_body_mut(id)?.faction;
        match target {
            InterceptTarget::Own(o) => {
                let ok = o != id && self.body(o).is_some_and(|b| b.faction == faction && b.alive_at(t));
                if !ok {
                    return Err(OrderError::InvalidTarget);
                }
            }
            InterceptTarget::Contact(c) => {
                let has_track = self.received_picture(id).and_then(|p| p.contacts.get(&c)).is_some_and(|c|
                    c.usable_track(t).is_some() || (match_velocity && c.detection(t)>=sensors::DetectionLevel::Bearing
                        && t-c.last_received_at()<TRACK_STALE_S.value));
                if !has_track {
                    return Err(OrderError::NoTrack);
                }
            }
        }
        let order = if match_velocity { Order::Intercept(target) } else { Order::Flyby(target) };
        self.live_body_mut(id)?.autopilot = Some(Autopilot { order, status: AutopilotStatus::Manoeuvring });
        self.guide(id);
        Ok(())
    }

    pub fn append_waypoint(&mut self,id:BodyId,point:Vec2)->Result<(),OrderError> {
        self.ensure_not_jumping(id)?;
        let t=self.time;
        if !point.x.is_finite() || !point.y.is_finite() || self.system.inside(point,t,1.05).is_some() {
            return Err(OrderError::InvalidTarget);
        }
        let b=self.live_body_mut(id)?;
        if b.kind!=BodyKind::Ship {return Err(OrderError::InvalidTarget);}
        let active=b.autopilot.is_some_and(|a|a.order==Order::Route && a.status!=AutopilotStatus::Passed);
        if active && let Some(route)=&mut b.route {
            if route.points.len()>=256 || (point-*route.points.last().unwrap()).length()<1.0 {return Err(OrderError::InvalidTarget);}
            route.points.push(point);
        } else {
            let start=b.trajectory.state_at(t).unwrap().pos;
            if (point-start).length()<1.0 {return Err(OrderError::InvalidTarget);}
            b.route=Some(crate::route::FlightRoute::new(start,point));
        }
        b.autopilot=Some(Autopilot {order:Order::Route,status:AutopilotStatus::Manoeuvring});
        self.guide(id);
        Ok(())
    }

    /// Fly to `point` in minimal time and stop there, in the frame of the celestial body
    /// whose sphere of influence contains it.
    pub fn set_move(&mut self, id: BodyId, point: Vec2) -> Result<(), OrderError> {
        self.ensure_not_jumping(id)?;
        let t = self.time;
        self.live_body_mut(id)?;
        if self.system.inside(point, t, 1.05).is_some() {
            return Err(OrderError::InvalidTarget);
        }
        let frame = self.system.frame_for(point, t);
        let offset = point - self.system.state(frame, t).pos;
        self.live_body_mut(id)?.autopilot = Some(Autopilot { order: Order::MoveTo { frame, offset }, status: AutopilotStatus::Manoeuvring });
        self.guide(id);
        Ok(())
    }

    /// Come to rest relative to the local frame as quickly as the drive allows.
    pub fn set_all_stop(&mut self, id: BodyId) -> Result<(), OrderError> {
        self.ensure_not_jumping(id)?;
        let t = self.time;
        let b = self.live_body_mut(id)?;
        let s = b.trajectory.state_at(t).unwrap();
        let limit = b.navigation_accel();
        let frame = self.system.frame_for(s.pos, t);
        let v_rel = s.vel - self.system.state(frame, t).vel;
        let stop_distance = v_rel.dot(v_rel) / (2.0 * 0.8 * limit);
        let point = s.pos + v_rel.normalized() * stop_distance;
        let offset = point - self.system.state(frame, t).pos;
        self.live_body_mut(id)?.autopilot = Some(Autopilot { order: Order::MoveTo { frame, offset }, status: AutopilotStatus::Manoeuvring });
        self.guide(id);
        Ok(())
    }

    /// Cap autopilot thrust at `accel` km/s².
    pub fn set_drive_limit(&mut self, id: BodyId, accel: f64) -> Result<(), OrderError> {
        self.ensure_not_jumping(id)?;
        self.live_body_mut(id)?.drive_limit = accel.max(0.0);
        self.guide(id);
        Ok(())
    }

    /// Launch a missile from `id` at one of its faction's tracked contacts.
    pub fn queue_launch(&mut self, id: BodyId, target: ContactId, payload: Payload) -> Result<(), OrderError> {
        if payload==Payload::Beam {return Err(OrderError::InvalidTarget);}
        let t = self.time;
        let b = self.live_body_mut(id)?;
        if b.kind != BodyKind::Ship { return Err(OrderError::InvalidTarget); }
        let effectiveness=b.operating_effectiveness(payload.launcher_system());
        if effectiveness==0.0 {return Err(OrderError::PowerOrHeat);}
        if b.magazine[payload.index()] <= b.missile_queued[payload.index()] {
            return Err(OrderError::EmptyMagazine);
        }
        let count=b.volley_size(payload).min(b.magazine[payload.index()]-b.missile_queued[payload.index()]);
        if count==0 {return Err(OrderError::Unarmed);}
        let when = t.max(b.missile_ready_at[payload.index()]).max(b.missile_queue_ready_at[payload.index()]);
        if !self.received_picture(id).is_some_and(|p|p.contacts.get(&target).is_some_and(|c|payload!=Payload::Kinetic || c.detection(t)>=sensors::DetectionLevel::Resolved)) {
            return Err(OrderError::NoTrack);
        }
        if when <= t {
            self.launch_volley(id, target, payload,count)?;
        } else {
            self.bodies[id.0 as usize].missile_queued[payload.index()] += count;
            self.scheduler.schedule(when, Event::QueuedLaunch(id, target, payload, self.bodies[id.0 as usize].launch_generation,count));
        }
        self.bodies[id.0 as usize].missile_queue_ready_at[payload.index()] = when + payload.launch_interval();
        Ok(())
    }

    /// Execute a launch now; queued launches use this same rate and inventory gate.
    pub fn launch_volley(&mut self,id:BodyId,target:ContactId,payload:Payload,reserved:u32)->Result<Vec<BodyId>,OrderError> {
        if payload==Payload::Beam {return Err(OrderError::InvalidTarget);}
        let b=self.live_body_mut(id)?;
        let count=b.volley_size(payload).min(reserved).min(b.magazine[payload.index()]);
        if count==0 {return Err(OrderError::PowerOrHeat);}
        let bearing=self.received_picture(id).and_then(|p|p.contacts.get(&target)).map(|c|match c.last.measurement {
            Measurement::Bearing {bearing,..}|Measurement::BearingRange {bearing,..}=>bearing}).ok_or(OrderError::NoTrack)?;
        let side=Vec2::new(-bearing.sin(),bearing.cos());let mut rounds=Vec::new();
        for i in 0..count {
            let offset=side*((i as f64-(count-1) as f64*0.5)*crate::units::LIGHT_SECOND);
            rounds.push(self.launch_offset(id,target,payload,offset,i>0)?);
        }
        Ok(rounds)
    }
    pub fn launch(&mut self, id: BodyId, target: ContactId, payload: Payload) -> Result<BodyId, OrderError> {
        self.launch_offset(id,target,payload,Vec2::ZERO,false)
    }
    fn launch_offset(&mut self, id: BodyId, target: ContactId, payload: Payload, offset:Vec2, same_volley:bool) -> Result<BodyId, OrderError> {
        if payload==Payload::Beam {return Err(OrderError::InvalidTarget);}
        let t = self.time;
        let b = self.live_body_mut(id)?;
        let effectiveness=b.operating_effectiveness(payload.launcher_system());
        if effectiveness==0.0 {return Err(OrderError::PowerOrHeat);}
        if b.kind != BodyKind::Ship {
            return Err(OrderError::InvalidTarget);
        }
        if b.magazine[payload.index()] == 0 {
            return Err(OrderError::EmptyMagazine);
        }
        if !same_volley && t < b.missile_ready_at[payload.index()] {
            return Err(OrderError::LauncherRecharging);
        }
        let faction = b.faction;
        let contact=self.received_picture(id).and_then(|p|p.contacts.get(&target)).ok_or(OrderError::NoTrack)?;
        if payload==Payload::Kinetic && contact.detection(t)<sensors::DetectionLevel::Resolved {return Err(OrderError::NoTrack);}
        let bearing=match contact.last.measurement {
            Measurement::Bearing {bearing,..}|Measurement::BearingRange {bearing,..}=>bearing,
        };
        let search_heading=Vec2::new(bearing.cos(),bearing.sin());
        let target_body = self.body_for_contact(faction,target).ok_or(OrderError::InvalidTarget)?;

        let fired = self.bodies.iter().filter(|m| m.missile.is_some_and(|ms| ms.launcher == id)).count() + 1;
        let b = &mut self.bodies[id.0 as usize];
        b.magazine[payload.index()] -= 1;
        b.missile_ready_at[payload.index()] = t + payload.launch_interval();
        let name = format!("{} M{fired}", b.name);
        let mut start = b.trajectory.state_at(t).expect("alive");start.pos=start.pos+offset;
        let dv = payload.delta_v();
        let mid = BodyId(self.bodies.len() as u32);
        self.bodies.push(Body {beam_aim:weapon_fit::BeamAim::Hull,beam_mode:BeamMode::Damage,disrupted_until:0.0,display_class:None,withdrawing:false,
            jump:None,jump_ready_at:0.0,step_generation:0,
            controls:controls::Controls::default(),activity:Default::default(),
            ship_class: None,facing:0.0,turn_target:0.0,facing_at:0.0,spinal_ready_at:0.0,spinal_tracking:None,
            damage:crate::damage::Damage::default(),
            interceptor_battery:None,interceptor:None,
            point_defence: None,
            has_screen: false,
            baseline_emission_factor: if payload==Payload::Nuclear {0.001} else {1.0},
            visibility_multiplier:1.0,
            sensors: sensors::SensorSuite::MISSILE,
            decoys:0,decoy:false,
            probes: 0,
            probe_burn_until: None,
            probe_destination: None,
            probe_ping_at: 0.0,
            thermal: crate::thermal::Thermal { last_t: t, ..Default::default() },
            launch_generation: 0,
            name,
            kind: BodyKind::Missile,
            faction,
            trajectory: Trajectory::new(t, start),
            commanded: Vec2::ZERO,
            autopilot: None,
            route:None,
            avoidance: Avoidance { thrust: Vec2::ZERO, active: false, impossible: false },
            drive_limit: f64::INFINITY,
            magazine: [0; 2],
            missile_ready_at: [0.0; 2],
            missile_queued: [0; 2],
            missile_queue_ready_at: [0.0; 2],
            armed: true,
            controllable: false,
            beam_ready_at: 0.0,
            beam_target: None,
            beam_auto: false,
            beam_order: 0,
            beam_emitted_j: 0.0,
            last_beam: None,
            screen_up: false,

            hull_j: 0.0,
            missile: Some(MissileState {
                payload,
                target,
                launcher: id,
                phase: Phase::Burn,
                dv_left: dv,
                burn_left: payload.boost_budget(),
                search_heading,
                active_seeker: false,
                seeker: None,
                local_fix: None,
                last_guide: t,
                target_body,
                launched_at: start.pos,
            }),
        });
        self.last_step.push(t);
        self.report_launch(mid);
        self.start_probability_missile(mid);
        self.scheduler.schedule(t, Event::MissileGuide(mid));
        Ok(mid)
    }

    /// One missile guidance cycle: account fuel, check for a hit since the last cycle,
    /// sense, pick the phase, fire or steer, and schedule the next cycle.
    fn guide_missile(&mut self,id:BodyId) {
        self.guide_probability_weapon(id);
    }

    /// Aim only from the faction's causally received track. Truth is retained solely
    /// for resolving the intersection after the emitted pulse travels at c.
    pub fn arm_beams(&mut self, id: BodyId) -> Result<(), OrderError> {
        let b = self.live_body_mut(id)?;
        if b.kind != BodyKind::Ship || !b.armed || b.ship_class==Some(ShipClass::Picket) { return Err(OrderError::Unarmed); }
        b.beam_auto = true;
        b.beam_target = None;
        b.beam_order += 1;
        let order = b.beam_order;
        self.control_beam(id, order);
        Ok(())
    }

    pub fn engage_beam(&mut self, id: BodyId, target: Option<ContactId>) -> Result<(), OrderError> {
        let b = self.live_body_mut(id)?;
        if b.kind != BodyKind::Ship || !b.armed || b.ship_class==Some(ShipClass::Picket) { return Err(OrderError::Unarmed); }
        let faction = b.faction;
        if let Some(target) = target
            && !self.perceptions.get(&faction).and_then(|p| p.contacts.get(&target)).is_some_and(|c| c.track.is_some())
        { return Err(OrderError::NoTrack); }
        let b = &mut self.bodies[id.0 as usize];
        b.beam_target = target;
        b.beam_auto = false;
        b.beam_order += 1;
        let order = b.beam_order;
        self.control_beam(id, order);
        Ok(())
    }

    /// Newer of this ship's own range fixes and the flagship picture, already propagated to now.
    fn firing_solution(&self,shooter:BodyId,target:ContactId)->Option<crate::mind::Track> {
        self.firing_solution_from(shooter,target,self.received_picture(shooter))
    }
    /// As `firing_solution`, with the delivered picture already looked up. Finding it solves
    /// a light-time root against the flagship's history, once per ship rather than per contact.
    fn firing_solution_from(&self,shooter:BodyId,target:ContactId,delivered:Option<&Perception>)->Option<crate::mind::Track> {
        let t=self.time;
        let sys=&self.system;
        // Choose the picture first. Propagating a track is the expensive part, and only one is used.
        fn usable(picture:&Perception,target:ContactId,t:f64)->Option<(f64,&crate::mind::Contact)> {
            let contact=picture.contacts.get(&target)?;
            let born=contact.track.as_ref()?.t;
            contact.can_estimate(t).then_some((born,contact))
        }
        let local=self.local_pictures.get(&shooter).and_then(|p|usable(p,target,t));
        let uplink=delivered.and_then(|p|usable(p,target,t));
        let chosen=match (local,uplink) {
            (Some((born,_)),Some((other,remote))) if other>born => remote,
            (Some((_,contact)),_) => contact,
            (None,Some((_,contact))) => contact,
            (None,None) => return None,
        };
        chosen.estimate(t,sys)
    }

    /// Expected coupled energy using only the aim track and its transverse
    /// uncertainty at pulse arrival, including pointing jitter. This is a firing
    /// policy, not knowledge of the target's actual future manoeuvres.
    pub fn beam_solution(&self,id:BodyId,target:ContactId)->Option<BeamSolution> {
        self.state(id,self.time)?;
        let track=self.firing_solution(id,target)?;
        self.beam_solution_on(id,&track)
    }
    fn beam_solution_on(&self,id:BodyId,track:&crate::mind::Track)->Option<BeamSolution> {
        let origin=self.state(id,self.time)?.pos;
        let range=(track.pos()-origin).length();
        let predicted=track.at(self.time+range/crate::units::C,&self.system);
        let direction=(predicted.pos()-origin).normalized();
        let transverse=Vec2::new(-direction.y,direction.x);
        let p=predicted.pos_cov();
        let variance=(transverse.x*transverse.x*p[0][0]+2.0*transverse.x*transverse.y*p[0][1]
            +transverse.y*transverse.y*p[1][1]).max(0.0)+(range*SHIP_BEAM_POINTING_RAD.value).powi(2);
        let spot=(range*SHIP_BEAM_DIVERGENCE.value).max(SHIP_RADIUS_KM.value);
        let energy=SHIP_BEAM_ENERGY_J.value*self.bodies[id.0 as usize].ship_class.map_or(1.0,ShipClass::beam_power);
        let fraction=self.bodies[id.0 as usize].beam_coherence(self.time)*beam_range_factor(range)*(SHIP_RADIUS_KM.value/spot).powi(2)/(1.0+2.0*variance/(spot*spot)).sqrt();
        let expected=energy*fraction;
        // Inside the automatic band a shot still has to be predicted to couple.
        // A zero-energy solution spends the same waste heat as a hit and drops thrust to nothing.
        let close=range<=SHIP_BEAM_AUTO_RANGE_LS.value*crate::units::LIGHT_SECOND
            && expected>=SHIP_BEAM_MIN_EXPECTED_J.value;
        let extended=variance<=4.0*spot*spot && expected>=SHIP_BEAM_MIN_EXPECTED_J.value.max(0.05*energy);
        Some(BeamSolution {range_km:range,flight_s:range/crate::units::C,aim_sigma_km:variance.sqrt(),spot_km:spot,
            expected_j:expected,coupled_fraction:fraction,worth_firing:close||extended})
    }
    fn beam_auto_target(&self,id:BodyId,faction:FactionId,origin:Vec2)->Option<ContactId> {
        let battleship=self.bodies[id.0 as usize].ship_class==Some(ShipClass::Battleship);
        let mut seen=Vec::new();
        let delivered=self.received_picture(id);
        for picture in [delivered,self.local_pictures.get(&id)].into_iter().flatten() {
            for c in picture.contacts.values() {
                if self.contact_retired(faction,c.id) {continue;}
                if self.body_for_contact(faction,c.id).is_some_and(|target|self.bodies[target.0 as usize].kind==BodyKind::Missile) {continue;}
                let Some(tr)=c.track.as_ref() else {continue;};
                seen.push((c.id,(tr.pos()-origin).length()));
            }
        }
        // One solution per contact. A contact held in both pictures, and each worth test, share it.
        let mut verdicts:BTreeMap<ContactId,bool>=BTreeMap::new();
        seen.into_iter().filter(|(target,_)| *verdicts.entry(*target).or_insert_with(|| {
            let Some(track)=self.firing_solution_from(id,*target,delivered) else {return false};
            let solution=self.beam_solution_on(id,&track);
            self.beam_worth(id,solution.as_ref()) || (battleship && self.spinal_worth(id,solution.as_ref()))
        })).min_by(|a,b| a.1.total_cmp(&b.1)).map(|(id,_)| id)
    }

    fn beam_worth_firing(&self,id:BodyId,target:ContactId)->bool {
        self.beam_worth(id,self.beam_solution(id,target).as_ref())
    }
    fn beam_worth(&self,id:BodyId,solution:Option<&BeamSolution>)->bool {
        solution.is_some_and(|s|s.worth_firing && (self.bodies[id.0 as usize].beam_mode==BeamMode::Damage || s.range_km<=weapon_fit::INTERFERENCE_RANGE_LS*crate::units::LIGHT_SECOND))
    }

    /// The spinal footprint is ten times the main-beam spot and ignores the main-beam range taper.
    /// It still has to be predicted to return a useful fraction of its own pulse, or the mount pins the tank.
    fn spinal_worth_firing(&self,id:BodyId,target:ContactId)->bool {
        self.spinal_worth(id,self.beam_solution(id,target).as_ref())
    }
    fn spinal_worth(&self,id:BodyId,solution:Option<&BeamSolution>)->bool {
        let Some(solution)=solution else {return false};
        let limit=10.0*SHIP_BEAM_AUTO_RANGE_LS.value*crate::units::LIGHT_SECOND;
        if solution.range_km>limit || solution.spot_km<=0.0 {return false;}
        let broad=solution.spot_km*10.0;
        let variance=solution.aim_sigma_km*solution.aim_sigma_km;
        let energy=10.0*SHIP_BEAM_ENERGY_J.value*self.bodies[id.0 as usize].ship_class.map_or(1.0,ShipClass::beam_power);
        let fraction=self.bodies[id.0 as usize].beam_coherence(self.time)/(1.0+2.0*variance/(broad*broad)).sqrt();
        energy*fraction>=SHIP_BEAM_MIN_EXPECTED_J.value.max(0.05*energy)
    }

    fn control_beam(&mut self, id: BodyId, order: u64) {
        let b = &self.bodies[id.0 as usize];
        if b.beam_order==order && b.trajectory.end().is_none() && matches!(b.jump,Some(jump::JumpState::Transit {..})) {
            self.scheduler.schedule(self.time+1.0,Event::BeamControl(id,order));return;
        }
        if !b.alive_at(self.time) || b.beam_order != order || b.ship_class==Some(ShipClass::Picket) { return; }
        let automatic = b.beam_auto;
        let faction = b.faction;
        let origin = b.trajectory.state_at(self.time).unwrap().pos;
        let directed = b.beam_target;
        let target = if automatic { self.beam_auto_target(id, faction, origin) } else { directed };
        if automatic { self.bodies[id.0 as usize].beam_target = target; }
        let Some(target) = target else {
            self.bodies[id.0 as usize].spinal_tracking=None;
            if automatic { self.scheduler.schedule(self.time + 1.0, Event::BeamControl(id, order)); }
            return;
        };
        if self.bodies[id.0 as usize].ship_class==Some(ShipClass::Battleship) {
            let resolved=self.local_pictures.get(&id).and_then(|p|p.contacts.get(&target)).is_some_and(|c|c.detection(self.time)>=sensors::DetectionLevel::Resolved)
                || self.received_picture(id).and_then(|p|p.contacts.get(&target)).is_some_and(|c|c.detection(self.time)>=sensors::DetectionLevel::Resolved);
            let aim=resolved.then(|| self.firing_solution(id,target)).flatten().map(|t|t.pos()-origin);
            self.bodies[id.0 as usize].spinal_tracking=aim;
            if let Some(aim)=aim {self.bodies[id.0 as usize].face_toward(self.time,aim);}
            if self.spinal_worth_firing(id,target) {let _=self.fire_spinal(id,target);}
        }
        if self.firing_solution(id,target).is_some() && (!automatic || self.beam_worth_firing(id,target)) {
            let _ = self.fire_beam(id, target);
        }
        let next = (self.time + 1.0).max(self.bodies[id.0 as usize].beam_ready_at);
        self.scheduler.schedule(next, Event::BeamControl(id, order));
    }

    pub fn fire_beam(&mut self, id: BodyId, target: ContactId) -> Result<(), OrderError> {
        self.ensure_not_jumping(id)?;
        let t = self.time;
        let b = self.live_body_mut(id)?;
        if b.kind != BodyKind::Ship || !b.armed || b.ship_class==Some(ShipClass::Picket) { return Err(OrderError::Unarmed); }
        let effectiveness=if b.beam_mode==BeamMode::Interference {b.operating_effectiveness(crate::damage::System::Beam).min(b.operating_effectiveness(crate::damage::System::Ecm))} else {b.operating_effectiveness(crate::damage::System::Beam)};
        if effectiveness==0.0 {return Err(OrderError::PowerOrHeat);}
        if t < b.beam_ready_at { return Err(OrderError::BeamRecharging); }
        b.advance_thermal(t);
        let energy=SHIP_BEAM_ENERGY_J.value*b.ship_class.map_or(1.0,ShipClass::beam_power);
        if !b.thermal.can_fire_energy(energy) { return Err(OrderError::PowerOrHeat); }
        let faction = b.faction;
        let origin = b.trajectory.state_at(t).unwrap().pos;
        let track = self.firing_solution(id, target).ok_or(OrderError::NoTrack)?;
        let mut flight = (track.at(t, &self.system).pos() - origin).length() / crate::units::C;
        for _ in 0..12 {
            flight = (track.at(t + flight, &self.system).pos() - origin).length() / crate::units::C;
        }
        let aim = track.at(t + flight, &self.system).pos() - origin;
        if !flight.is_finite() || aim.length() == 0.0 { return Err(OrderError::InvalidTarget); }
        let target_body = self.body_for_contact(faction,target).ok_or(OrderError::InvalidTarget)?;
        let interference=self.bodies[id.0 as usize].beam_mode==BeamMode::Interference;
        if interference && (aim.length()>weapon_fit::INTERFERENCE_RANGE_LS*crate::units::LIGHT_SECOND
            || self.bodies[target_body.0 as usize].kind!=BodyKind::Ship
            || self.bodies[target_body.0 as usize].faction==faction) {return Err(OrderError::InvalidTarget);}
        let coherence=self.bodies[id.0 as usize].beam_coherence(t);
        let angle = bearing_of(aim) + SHIP_BEAM_POINTING_RAD.value * self.rng.gaussian();
        let direction = Vec2::new(angle.cos(), angle.sin());
        // A system group is a small aim point. Past the aimed range the pulse is laid on the hull.
        let held=self.bodies[id.0 as usize].beam_aim;
        let aimed=if !held.systems().is_empty() && aim.length()>BEAM_AIMED_RANGE_LS.value*crate::units::LIGHT_SECOND {weapon_fit::BeamAim::Hull} else {held};
        let beam = Beam { aim:aimed,interference,coherence,missile: id, target: target_body, front: Front { origin, t_emit: t }, direction,
            ship_energy_j: energy,spinal:false };
        self.bodies[id.0 as usize].beam_ready_at = t + SHIP_BEAM_RECHARGE_S.value/effectiveness;
        self.bodies[id.0 as usize].thermal.fire_energy(energy);
        self.bodies[id.0 as usize].beam_emitted_j += energy;
        self.bodies[id.0 as usize].last_beam = Some((t, origin, origin + direction * aim.length()));
        self.record_beam(t,origin,if interference {CombatKind::InterferencePulse} else {CombatKind::BeamPulse},id,target_body,faction);
        self.scheduler.schedule(t + flight.max(0.001), Event::Beam(beam));
        Ok(())
    }

    /// Battleship forward mount, sharing power/heat and beam fire-control orders.
    pub fn fire_spinal(&mut self,id:BodyId,target:ContactId)->Result<(),OrderError> {
        self.ensure_not_jumping(id)?;
        let t=self.time;let b=self.live_body_mut(id)?;
        if b.ship_class!=Some(ShipClass::Battleship) {return Err(OrderError::Unarmed);}
        if t<b.spinal_ready_at {return Err(OrderError::BeamRecharging);}
        b.advance_thermal(t);
        let energy=10.0*SHIP_BEAM_ENERGY_J.value*b.ship_class.map_or(1.0,ShipClass::beam_power);
        let effectiveness=b.operating_effectiveness(crate::damage::System::Beam);
        if effectiveness<=0.0 || !b.thermal.can_fire_energy(energy) {return Err(OrderError::PowerOrHeat);}
        let faction=b.faction;let origin=b.trajectory.state_at(t).unwrap().pos;let heading=b.heading_at(t);
        let resolved=self.local_pictures.get(&id).and_then(|p|p.contacts.get(&target)).is_some_and(|c|c.detection(t)>=sensors::DetectionLevel::Resolved)
            || self.received_picture(id).and_then(|p|p.contacts.get(&target)).is_some_and(|c|c.detection(t)>=sensors::DetectionLevel::Resolved);
        if !resolved {return Err(OrderError::NoTrack);}
        let tr=self.firing_solution(id,target).ok_or(OrderError::NoTrack)?;
        let flight=(tr.pos()-origin).length()/crate::units::C;
        let aim=tr.at(t+flight,&self.system).pos()-origin;
        if aim.length()>10.0*SHIP_BEAM_AUTO_RANGE_LS.value*crate::units::LIGHT_SECOND || heading.dot(aim.normalized())<2.0_f64.to_radians().cos() {return Err(OrderError::InvalidTarget);}
        let target_body=self.body_for_contact(faction,target).ok_or(OrderError::InvalidTarget)?;
        let b=&mut self.bodies[id.0 as usize];
        b.spinal_ready_at=t+120.0/effectiveness;
        b.thermal.fire_energy(energy);
        b.beam_emitted_j+=energy;b.last_beam=Some((t,origin,origin+aim));
        self.record_beam(t,origin,CombatKind::SpinalPulse,id,target_body,faction);
        self.scheduler.schedule(t+flight.max(0.001),Event::Beam(Beam {aim:weapon_fit::BeamAim::Hull,interference:false,coherence:self.bodies[id.0 as usize].beam_coherence(t),missile:id,target:target_body,front:Front {origin,t_emit:t},direction:aim.normalized(),ship_energy_j:energy,spinal:true}));
        Ok(())
    }

    /// A laser beam's light has had time to reach its target: did the ray pass close
    /// enough to where the target really was when the light got there?
    fn resolve_beam(&mut self, beam: Beam) {
        let traj = self.bodies[beam.target.0 as usize].trajectory.clone();
        if std::env::var("LUMINAL_DEBUG").is_ok() { eprintln!("  beam resolve at {:.2} emitted {:.2} target end {:?}", self.time, beam.front.t_emit, traj.end()); }
        let Some(t_arr) = beam.front.arrival(&traj, beam.front.t_emit, self.time) else {
            if traj.end().is_none() {
                // The target can move after the shot. Keep the emitted pulse alive
                // until its light reaches the target; never steer it after emission.
                let Some(state)=traj.state_at(self.time) else {
                    if let Some(jump::JumpState::Transit {arrive_at,..})=self.bodies[beam.target.0 as usize].jump {
                        self.scheduler.schedule(arrive_at,Event::Beam(beam));
                    }
                    return;
                };
                let range = (state.pos - beam.front.origin).length();
                if range<=beam.front.radius_at(self.time) {return;}
                let wait = ((range - beam.front.radius_at(self.time)) / crate::units::C).max(0.001);
                self.scheduler.schedule(self.time + wait, Event::Beam(beam));
            }
            return;
        };
        let Some(s) = traj.state_at(t_arr) else { return };
        let rel = s.pos - beam.front.origin;
        let along = rel.dot(beam.direction);
        let miss = (rel - beam.direction * along).length();
        let blocked = self.system.occluder(beam.front.origin, beam.front.t_emit, s.pos, t_arr).is_some();
        self.debug_note("BEAM_RESULT",format!("shooter={:?} target={:?} arrival={t_arr:.6} miss_km={miss} along_km={along} blocked={blocked}",beam.missile,beam.target));
        {
            let energy=beam.ship_energy_j;
            if along > 0.0 && !blocked {
                let spot = (along * SHIP_BEAM_DIVERGENCE.value).max(SHIP_RADIUS_KM.value);
                // Gaussian fluence sampled over the target's projected area. The
                // intercepted fraction is bounded, so widening a beam cannot create energy.
                let fraction = if beam.spinal {
                    // Broad terminal footprint, with a hard 10x nominal beam envelope.
                    let broad=spot*10.0;
                    if rel.length()<=10.0*SHIP_BEAM_AUTO_RANGE_LS.value*crate::units::LIGHT_SECOND {(-miss*miss/(broad*broad)).exp()} else {0.0}
                } else {beam_range_factor(rel.length())*(SHIP_RADIUS_KM.value / spot).powi(2) * (-miss * miss / (spot * spot)).exp()};
                if beam.interference {
                    // Fixed 15% defocusing, never additive. Another hit can refresh
                    // the eight-second lease, but cannot bank future duration.
                    if rel.length()<=weapon_fit::INTERFERENCE_RANGE_LS*crate::units::LIGHT_SECOND && fraction*beam.coherence>=0.10 {
                        self.bodies[beam.target.0 as usize].disrupted_until=self.bodies[beam.target.0 as usize].disrupted_until.max(t_arr+weapon_fit::INTERFERENCE_SECONDS);
                        self.record_combat(t_arr,s.pos,CombatKind::FireControlDisrupted,Some(beam.target),None);
                    }
                    return;
                }
                let coupled = energy * fraction * beam.coherence;
                if coupled > 0.0 {
                    self.deliver_aimed(beam.target, t_arr, coupled, Payload::Beam, beam.missile, beam.aim);
                }
            }
        }
    }

    fn live_body_mut(&mut self, id: BodyId) -> Result<&mut Body, OrderError> {
        let t = self.time;
        match self.bodies.get_mut(id.0 as usize) {
            Some(b) if b.alive_at(t) => Ok(b),
            Some(_) => Err(OrderError::Destroyed),
            None => Err(OrderError::InvalidTarget),
        }
    }

    /// One lateral burn off the received line of sight, then a coast once that
    /// component outruns the closing speed. `locked` keeps the side from flipping.
    fn lateral_evade(pos:Vec2,vel:Vec2,threat:Vec2,limit:f64,locked:Option<f64>)->(Vec2,f64) {
        let los=threat-pos;
        let bearing=if los.length()>1.0 {los.normalized()} else {Vec2::new(1.0,0.0)};
        let lateral=Vec2::new(-bearing.y,bearing.x);
        let closing=vel.dot(bearing);
        let sideways=vel.dot(lateral);
        let sign=locked.unwrap_or(if sideways.abs()>1.0 {sideways.signum()} else {1.0});
        let thrust=if sideways*sign>closing {Vec2::ZERO} else {lateral*(sign*limit)};
        (thrust,sign)
    }

    /// Recompute a body's thrust from its orders and the collision check, using only
    /// what its faction knows, and commit it if it changed.
    fn guide(&mut self, id: BodyId) {
        let t = self.time;
        let slew_at=self.refinement.screen_slew.get(&id).copied();
        let i = id.0 as usize;
        if self.bodies[i].alive_at(t) {self.bodies[i].advance_thermal(t);}
        let b = &self.bodies[i];
        let faction=b.faction;
        if b.missile.is_some() || b.interceptor.is_some() || matches!(b.kind,BodyKind::Probe|BodyKind::Station) {
            return;
        }
        let Some(s) = b.trajectory.state_at(t) else { return };
        let max_accel = b.max_accel();
        let limit = if matches!(b.autopilot.map(|a|a.order),Some(Order::Evade(_))) {max_accel} else {b.navigation_accel()};
        // No drive authority means ballistic drift, including collision avoidance.
        // Keep the standing order so guidance can resume after repairs.
        if max_accel<=0.0 {
            let b=&mut self.bodies[i];
            b.controls.evading=false;b.controls.evasion=None;
            b.avoidance=Avoidance {thrust:Vec2::ZERO,active:false,impossible:false};
            if b.trajectory.last().thrust!=Vec2::ZERO {b.trajectory.set_thrust(t,Vec2::ZERO).unwrap();}
            return;
        }
        // Use received tracks only. Prioritize the earliest predicted close approach.
        let incoming=if b.controls.evade==controls::Mode::Auto || matches!(b.autopilot.map(|a|a.order),Some(Order::Evade(_))) {self.received_picture(id).map(|picture|picture.contacts.values().filter(|c|
            c.resolved && !self.refinement.retired_contacts.contains(&(b.faction,c.id)) && t-c.last_received_at()<TRACK_STALE_S.value &&
            self.body_for_contact(b.faction,c.id).is_some_and(|other|self.bodies[other.0 as usize].kind==BodyKind::Missile && self.bodies[other.0 as usize].interceptor.is_none()))
            .filter_map(|c| {
                let track=c.estimate(t,&self.system)?;
                let missile=State {pos:track.pos(),vel:track.vel()};
                let delta=missile.pos-s.pos;
                let relative=missile.vel-s.vel;
                let closing=-delta.dot(relative);
                if closing<=0.0 {return None;}
                let eta=closing/relative.dot(relative).max(1e-12);
                let miss=(delta+relative*eta).length();
                if miss>0.1*delta.length()+crate::units::LIGHT_SECOND {return None;}
                let payload=self.body_for_contact(b.faction,c.id).and_then(|id|self.bodies[id.0 as usize].missile.map(|m|m.payload)).unwrap_or(Payload::Nuclear);
                let reserve=if payload==Payload::Nuclear {payload.correction_budget()} else {payload.delta_v()-35_164.6};
                let previous=b.controls.evasion.filter(|(id,_)|*id==c.id).map(|(_,held)|held);
                let plan=autopilot::evade_missile(s,missile,max_accel,t,previous);
                if !autopilot::evasion_worthwhile(s,missile,max_accel,plan,reserve,b.thermal.heat_fraction(),payload.acceleration_g()*crate::units::G0) {return None;}
                Some((c.id,eta,missile))
            }).collect::<Vec<_>>()).and_then(|threats| {
                let earliest=threats.iter().min_by(|a,b|a.1.total_cmp(&b.1))?;
                // Small changes in tied ETAs must not alternate escape plans.
                let retained=b.controls.evasion.and_then(|(id,_)|threats.iter().find(|m|m.0==id))
                    .filter(|held|held.1<=earliest.1*1.25+2.0);
                Some(*retained.unwrap_or(earliest))
            })} else {None};
        let automatic_evasion=b.controls.evade==controls::Mode::Auto && incoming.is_some()
            && !matches!(b.autopilot.map(|a|a.order),Some(Order::Evade(_)));
        let evasion=incoming.map(|(contact,_,missile)| {
            let previous=b.controls.evasion.filter(|(id,_)|*id==contact).map(|(_,held)|held);
            let plan=autopilot::evade_missile(s,missile,if automatic_evasion {max_accel} else {limit},t,previous);
            (contact,plan)
        });
        let mut route_progress=None;
        let mut eased_station=None;
        let mut drift_lock=None;
        let (mut desired, status) = if automatic_evasion {
            (evasion.unwrap().1.direction*max_accel,None)
        } else {match b.autopilot.map(|a| a.order) {
            Some(Order::Evade(target))=>if let Some((_,plan))=evasion {(plan.direction*limit,Some(AutopilotStatus::Manoeuvring))} else {
                let threat=match target {
                    InterceptTarget::Contact(c)=>self.received_picture(id).and_then(|p|p.contacts.get(&c))
                        .filter(|c|t-c.last_received_at()<TRACK_STALE_S.value)
                        .and_then(|c|c.estimate(t,&self.system)).map(|tr|tr.pos()),
                    InterceptTarget::Own(other)=>self.known_body(b.faction,other).and_then(|known|known.trajectory.state_at(t)).map(|st|st.pos),
                };
                match threat {
                    Some(at)=>{
                        let key=match target {InterceptTarget::Contact(c)=>c.0 as u64,InterceptTarget::Own(other)=>0x1_0000_0000|other.0 as u64};
                        let locked=b.controls.drift_side.filter(|(saved,_)|*saved==key).map(|(_,sign)|sign);
                        let (thrust,sign)=Self::lateral_evade(s.pos,s.vel,at,limit,locked);
                        drift_lock=Some((key,sign));
                        (thrust,Some(AutopilotStatus::Manoeuvring))
                    }
                    None=>(Vec2::ZERO,Some(AutopilotStatus::NoTrack)),
                }
            },
            Some(Order::Follow {target:flagship,offset})=>{
                let on_flagship=self.decider(faction,t)==Some(flagship);
                match self.known_body(b.faction,flagship).and_then(|known|known.trajectory.state_at(t)
                    .map(|state|(state,known.trajectory.thrust_at(t).unwrap_or(Vec2::ZERO)))) {
                    Some((target,burn))=>{
                        let ff=burn+self.system.gravity(target.pos,t)-self.system.gravity(s.pos,t);
                        // The admiral's wing dresses on the bearing and walks there.
                        // Other follows still step between the charge and a threat.
                        let offset=if on_flagship {
                            let desired=self.screen_station(id,flagship,offset,target);
                            if offset.length()>5.0*crate::units::LIGHT_SECOND {
                                let dt=slew_at.map(|at|(t-at).max(0.0)).unwrap_or(0.0);
                                let eased=ease_screen_offset(offset,desired,dt);
                                eased_station=Some(eased);
                                eased
                            } else {desired}
                        } else {self.escort_screen_offset(id,target.pos).unwrap_or(offset)};
                        let approach=autopilot::move_to(s,State {pos:target.pos+offset,vel:target.vel},ff,limit);
                        let holding=approach.gap.abs()<0.01*crate::units::LIGHT_SECOND && approach.rel_speed<1.0;
                        (approach.thrust,Some(if holding {AutopilotStatus::Holding} else {AutopilotStatus::Closing {eta:approach.eta,range:approach.gap}}))
                    },
                    None=>(Vec2::ZERO,Some(AutopilotStatus::NoTrack)),
                }
            },
            Some(Order::Alongside {target,offset})=>{
                match self.received_picture(id).and_then(|p|p.contacts.get(&target))
                    .and_then(|c|c.estimate(t,&self.system)).map(|tr|tr.at(t,&self.system)) {
                    Some(tr)=>{
                        let approach=autopilot::move_to(s,State {pos:tr.pos()+offset,vel:tr.vel()},tr.accel()-self.system.gravity(s.pos,t),limit).on_track(100.0);
                        let holding=approach.gap.abs()<0.01*crate::units::LIGHT_SECOND && approach.rel_speed<1.0;
                        (approach.thrust,Some(if holding {AutopilotStatus::Holding} else {AutopilotStatus::Closing {eta:approach.eta,range:approach.gap}}))
                    },
                    None=>(Vec2::ZERO,Some(AutopilotStatus::NoTrack)),
                }
            },
            Some(Order::Flyby(_) | Order::Route) if b.autopilot.is_some_and(|a|a.status==AutopilotStatus::Passed)=>
                (Vec2::ZERO,Some(AutopilotStatus::Passed)),
            Some(Order::Route)=>{
                let (thrust,progress,done)=b.route.as_ref().map_or((Vec2::ZERO,0.0,true),|route|
                    route.guide(s,limit,self.system.gravity(s.pos,t)));
                route_progress=Some(progress);
                (thrust,Some(if done {AutopilotStatus::Passed} else {AutopilotStatus::Manoeuvring}))
            },
            None => {
                let commanded=b.commanded;
                (if commanded.length()>limit {commanded.normalized()*limit} else {commanded},None)
            },
            Some(Order::Orbit { celestial, radius, sense }) => {
                let thrust = autopilot::orbit_thrust(&self.system, celestial, s, t, radius, sense, limit);
                let c = self.system.state(celestial, t);
                let rel = s.pos - c.pos;
                let settled = ((rel.length() - radius) / radius).abs() < 0.02 && thrust.length() < 0.01 * crate::units::G0;
                (thrust, Some(if settled { AutopilotStatus::Holding } else { AutopilotStatus::Manoeuvring }))
            }
            Some(Order::Intercept(target) | Order::Flyby(target) | Order::KeepRange(target,_) | Order::CombatRange(target,_)) => {
                let flyby = matches!(b.autopilot.map(|a| a.order), Some(Order::Flyby(_)));
                let keep=match b.autopilot.map(|a|a.order) {Some(Order::KeepRange(_,r))=>Some(r),Some(Order::CombatRange(_,standoff))=>Some(autopilot::combat_range(standoff,b.magazine[Payload::Nuclear.index()]>0)),_=>None};
                // The wingman's picture left the flagship one light-time ago. A fix that was
                // fresh on departure is still a course; fire control keeps the stricter window.
                let slack=self.received_picture_epoch(id).map_or(0.0,|epoch|(t-epoch).max(0.0));
                let known = match target {
                    InterceptTarget::Own(o) => self.known_body(b.faction,o).and_then(|known|
                        known.trajectory.state_at(t).map(|ts| (ts,known.trajectory.thrust_at(t).unwrap_or(Vec2::ZERO)))),
                    InterceptTarget::Contact(c) => self
                        .received_picture(id)
                        .and_then(|p| p.contacts.get(&c))
                        .and_then(|c| c.estimate_slack(t,&self.system,slack))
                        .map(|tr| {
                            let now = tr.at(t, &self.system);
                            (State { pos: now.pos(), vel: now.vel() }, now.accel())
                        }),
                };
                match known {
                    None => {
                        let bearing=if let InterceptTarget::Contact(c)=target {
                            self.received_picture(id).and_then(|p|p.contacts.get(&c))
                                .filter(|c|t-c.last_received_at()<TRACK_STALE_S.value+slack)
                                .map(|c|match c.last.measurement {Measurement::Bearing {bearing,..}|Measurement::BearingRange {bearing,..}=>bearing})
                        } else {None};
                        if !flyby && !matches!(b.autopilot.map(|a|a.order),Some(Order::CombatRange(..))) && let Some(bearing)=bearing {
                            let direction=Vec2::new(bearing.cos(),bearing.sin());
                            (direction*limit,Some(AutopilotStatus::Manoeuvring))
                        }
                        else {(Vec2::ZERO,Some(AutopilotStatus::NoTrack))}
                    },
                    Some((ts, ta)) if flyby => {
                        let r = autopilot::flyby(s, ts, ta, limit);
                        let opening = (ts.pos - s.pos).dot(ts.vel - s.vel) >= 0.0;
                        // Require a real approach first. An opening ship at the start
                        // of an order and a distant, noisy fix are not a completed pass.
                        let crossed = b.autopilot.is_some_and(|ap| matches!(ap.status,
                            AutopilotStatus::Closing {range, ..} if range.min(r.gap) <= crate::units::LIGHT_SECOND.max(r.rel_speed * SENSOR_FRAME_S.value)));
                        if r.gap < 1.0 || (opening && crossed) {
                            (Vec2::ZERO, Some(AutopilotStatus::Passed))
                        } else if opening {
                            (r.thrust, Some(AutopilotStatus::Manoeuvring))
                        } else {
                            (r.thrust, Some(AutopilotStatus::Closing {eta:r.eta,range:r.gap}))
                        }
                    }
                    Some((ts, ta)) => {
                        let ff = ta - self.system.gravity(s.pos, t);
                        let r = match keep {
                            Some(range) if matches!(b.autopilot.map(|a|a.order), Some(Order::CombatRange(..))) =>
                                autopilot::combat_approach(s, ts, ff, range, limit),
                            Some(range) => autopilot::keep_range(s, ts, ff, range, limit),
                            None => autopilot::rendezvous(s, ts, ff, limit),
                        };
                        let r = if matches!(target, InterceptTarget::Contact(_)) {
                            r.on_track(if keep.is_some() { 100.0 } else { 20.0 })
                        } else { r };
                        let holding = r.gap.abs() < keep.map_or(0.5*autopilot::STANDOFF_KM,|r|(r*0.01).max(500.0)) && r.rel_speed < 1.0;
                        let status = if holding { AutopilotStatus::Holding } else { AutopilotStatus::Closing { eta: r.eta, range: r.gap } };
                        (r.thrust, Some(status))
                    }
                }
            }
            Some(Order::MoveTo { frame, offset }) => {
                let f = self.system.state(frame, t);
                let dest = State { pos: f.pos + offset, vel: f.vel };
                // Keep pace with the frame and cancel local gravity.
                let ff = self.system.accel(frame, t) - self.system.gravity(s.pos, t);
                let m = autopilot::move_to(s, dest, ff, limit);
                // A location order finishes once, rather than station-keeping
                // forever and chasing tiny residual errors in alternating directions.
                let holding = b.autopilot.is_some_and(|a| a.status == AutopilotStatus::Holding)
                    || (m.gap < 1.0 && m.rel_speed < 0.01);
                let status = if holding { AutopilotStatus::Holding } else { AutopilotStatus::Closing { eta: m.eta, range: m.gap } };
                (if holding {Vec2::ZERO} else {m.thrust}, Some(status))
            }
        }
        };
        // Routine acceleration preserves thermal headroom for braking and defence.
        // Flyby and Evade deliberately use every currently available g.
        if !automatic_evasion && !b.controls.transport_alerted && b.autopilot.is_some_and(|ap|!matches!(ap.order,Order::Flyby(_)|Order::Evade(_)|Order::Follow {..}|Order::Alongside {..})) && desired.dot(s.vel)>0.0 {
            let reserve=1.0-0.5*((b.thermal.heat_fraction()-0.5)/0.3).clamp(0.0,1.0);
            let cap=b.unheated_max_accel()*reserve;
            if desired.length()>cap {desired=desired.normalized()*cap;}
        }
        // The orbit law steers to a safe radius by construction; everything else is
        // checked against every surface.
        let orbiting = !automatic_evasion && matches!(b.autopilot.map(|a| a.order), Some(Order::Orbit { .. }));
        let arrived = matches!(b.autopilot.map(|a| a.order), Some(Order::MoveTo { .. }))
            && status == Some(AutopilotStatus::Holding);
        let avoidance = if orbiting || arrived {
            Avoidance { thrust: desired, active: false, impossible: false }
        } else {
            autopilot::avoid(&self.system, s, t, desired, max_accel)
        };
        let b = &mut self.bodies[i];
        if let Some(lock)=drift_lock {b.controls.drift_side=Some(lock);}
        b.controls.evading=automatic_evasion;
        b.controls.evasion=evasion.map(|(id,mut plan)| {
            if avoidance.active && avoidance.thrust.length()>0.0 {
                plan=autopilot::EvasionBurn {direction:avoidance.thrust.normalized(),since:t,evaluated_at:t};
            }
            (id,plan)
        });
        if let Some(progress)=route_progress && let Some(route)=&mut b.route {route.progress=progress;}
        if arrived {b.commanded = Vec2::ZERO;}
        let faction = b.faction;
        let mut raised = vec![];
        if let (Some(a), Some(st)) = (&mut b.autopilot, status) {
            if matches!(st, AutopilotStatus::Holding | AutopilotStatus::Passed) && a.status != st {
                raised.push(AlertKind::OrderComplete(id));
            }
            a.status = st;
            if let Some(eased)=eased_station && let Order::Follow {offset,..}=&mut a.order {*offset=eased;}
        }
        if avoidance.active && !b.avoidance.active {
            raised.push(if avoidance.impossible { AlertKind::CollisionUnavoidable(id) } else { AlertKind::CollisionWarning(id) });
        } else if avoidance.impossible && !b.avoidance.impossible {
            raised.push(AlertKind::CollisionUnavoidable(id));
        }
        // Small trim corrections can be flown without turning the entire hull.
        // Explicit steering, avoidance and large braking turns still take priority.
        let trim = b.autopilot.is_some() && !automatic_evasion && !avoidance.active
            && avoidance.thrust.length() < (limit * 0.02).min(crate::units::G0);
        if let Some(direction) = b.spinal_tracking.or((!trim).then_some(avoidance.thrust)) {
            b.face_toward(t,direction);
        }
        b.avoidance = avoidance;
        if b.trajectory.last().thrust != avoidance.thrust {
            b.trajectory.set_thrust(t, avoidance.thrust).expect("orders apply at current time");
        }
        if eased_station.is_some() {self.refinement.screen_slew.insert(id,t);}
        for kind in raised {
            self.alert(Some(faction), kind);
        }
    }

    pub fn ping(&mut self, id: BodyId) -> bool {
        let t = self.time;
        let Some(b) = self.bodies.get(id.0 as usize).filter(|b| b.alive_at(t)) else { return false };
        let active=b.operating_effectiveness(crate::damage::System::Active);
        if !b.sensors.active || active==0.0 { return false; }
        let Some(s) = b.trajectory.state_at(t) else { return false };
        let signature_w = (emission_w(b.kind,b.baseline_emission_factor,b.trajectory.thrust_at(t).unwrap_or(Vec2::ZERO))+b.thermal.emission())
            * ACTIVE_EXPOSURE_RANGE.value.powi(2);
        let front = Front { origin: s.pos, t_emit: t };
        let pending = (0..self.bodies.len()).filter(|&j| self.bodies[j].faction!=b.faction && self.bodies[j].alive_at(t)).map(|j| BodyId(j as u32)).collect();
        let power_w=ACTIVE_PING_POWER_W.value * active * (b.sensor_rating()/100.0).powi(2) * if matches!(b.kind,BodyKind::Probe|BodyKind::Missile) { PROBE_SENSOR_FACTOR.value } else { 1.0 };
        self.pings.push(Ping { emitter: id, signature_w, front, pending, power_w,search_heading:b.missile.map(|m|m.search_heading) });
        if b.controls.emcon.is_some() && b.kind == BodyKind::Ship { let _ = self.set_emcon(id, false); }
        self.bodies[id.0 as usize].activity.ping_at = Some(t);
        // Capture same-tick thrust/screens so later receivers see the emission-time signature.
        self.snapshot_platform(id,t);
        self.ping_emissions.push((id, front));
        self.debug_note("PING",format!("emitter={id:?} origin={:?} power_w={power_w}",front.origin));
        true
    }

    /// Process every event up to `t`, then set the clock to `t`.
    pub fn advance_to(&mut self, t: f64) {
        self.advance_until_alert(t, None);
    }

    /// As `advance_to`, but stop at the first event that raises an alert for `watch`
    /// (or for everyone). Returns that alert; the clock then stands at its time.
    pub fn advance_until_alert(&mut self, t: f64, watch: Option<FactionId>) -> Option<Alert> {
        self.advance_until_alert_budgeted(t,watch,None)
    }
    /// GUI work budget: yield between events without skipping simulation time or
    /// removing queued events. Headless deterministic runs use no deadline.
    pub fn advance_until_alert_budgeted(&mut self,t:f64,watch:Option<FactionId>,deadline:Option<std::time::Instant>)->Option<Alert> {
        let mut count=0usize;
        loop {
            if count.is_multiple_of(32) && deadline.is_some_and(|d|std::time::Instant::now()>=d) {return None;}
            // Decide a hunt on its clock before integrating any later step, so a late arrival cannot win.
            if self.escape_is_due(t) {
                self.time=self.objective.as_ref().and_then(|o|o.escape_by).unwrap();
                self.resolve_escape_deadline();
                if let Some(alert)=self.watched_game_over(watch) {return Some(alert);}
            }
            let Some((te,ev))=self.scheduler.pop_due(t) else {break};
            count+=1;
            let timer=self.profile.as_ref().map(|_|std::time::Instant::now());
            let category=match ev {Event::InterceptorGuide(_)=>0,Event::TacticalFrame=>1,Event::SensorFrame=>2,Event::MissileGuide(_)=>3,Event::PointDefence(_)=>4,_=>5};
            self.time = te.max(self.time);
            let seen = self.alerts.len();
            match ev {
                Event::Scripted(index)=>self.run_scripted(index),
                Event::JumpDepart(id,at)=>self.jump_depart(id,at),
                Event::JumpArrive(id,at)=>self.jump_arrive(id,at),
                Event::InterceptorGuide(id)=>self.guide_interceptor(id),
                Event::PointDefence(id)=>self.point_defence_cycle(id),
                Event::PointDefencePulse(pulse)=>self.resolve_point_defence(pulse),
                Event::TacticalFrame => {
                    self.tactical_frame();
                    if self.rescue.is_some() { self.rescue_frame(); }
                    self.scheduler.schedule(self.time + TACTICAL_FRAME_S.value, Event::TacticalFrame);
                }
                Event::Step(id,generation) => {if self.bodies[id.0 as usize].step_generation==generation {self.step(id);}},
                Event::BeamControl(id, order) => self.control_beam(id, order),
                Event::SensorFrame => {
                    self.sensor_frame();
                    self.refresh_resolved_missiles();
                    self.scheduler.schedule(self.time + SENSOR_FRAME_S.value, Event::SensorFrame);
                }
                Event::MissileGuide(id) => self.guide_missile(id),
                Event::Beam(beam) => self.resolve_beam(beam),
                Event::QueuedLaunch(id, target, payload, generation,count) => {
                    let b = &mut self.bodies[id.0 as usize];
                    if b.launch_generation != generation { continue; }
                    if b.alive_at(self.time) && self.time<b.missile_ready_at[payload.index()] {
                        self.scheduler.schedule(b.missile_ready_at[payload.index()],Event::QueuedLaunch(id,target,payload,generation,count));
                        continue;
                    }
                    b.missile_queued[payload.index()] = b.missile_queued[payload.index()].saturating_sub(count);
                    let faction = b.faction;
                    if b.alive_at(self.time) && self.launch_volley(id, target, payload,count).is_err() {
                        self.alert(Some(faction), AlertKind::LaunchCancelled(id));
                    }
                }
            }
            if let (Some(profile),Some(timer))=(&mut self.profile,timer) {
                profile.seconds[category]+=timer.elapsed().as_secs_f64();
                profile.events[category]+=1;
                if profile.since.elapsed().as_secs_f64()>5.0 {
                    eprintln!("PROFILE sim={:.0}s wall={:.2}s seconds={:?} events={:?} [interceptor,tactical,sensors,missile,PD,other] sensor_parts={:?} [ping,echo,passive,relay,ingest]",self.time,profile.total.elapsed().as_secs_f64(),profile.seconds,profile.events,profile.sensor_parts);
                    profile.since=std::time::Instant::now();
                }
            }
            if let Some(w) = watch
                && let Some(a) = self.alerts[seen..].iter().filter(|a| a.faction.is_none_or(|f| f == w))
                    .min_by_key(|a|matches!(a.kind,AlertKind::NewContact(_)|AlertKind::ContactLost(_)))
            {
                return Some(a.clone());
            }
        }
        if t > self.time {
            self.time = t;
        }
        let pending=self.outcome.is_none();
        self.resolve_escape_deadline();
        if pending && let Some(alert)=self.watched_game_over(watch) {return Some(alert);}
        None
    }

    /// The next event is past an unreached escape clock that this advance will cross.
    fn escape_is_due(&self, until: f64) -> bool {
        let Some(deadline)=self.objective.as_ref().and_then(|o|o.escape_by) else {return false;};
        // `<=` so an event that lands on the clock is applied, and the next later step is not.
        self.outcome.is_none() && self.time<=deadline && deadline<=until
            && self.scheduler.next_time().is_none_or(|te| deadline<te)
    }

    fn watched_game_over(&self, watch: Option<FactionId>) -> Option<Alert> {
        let watch=watch?;
        self.alerts.iter().rev().find(|a| matches!(a.kind, AlertKind::GameOver) && a.faction.is_none_or(|f| f==watch)).cloned()
    }

    /// `defeat` is inside the region at `escape_by`, or the defender wins at that instant.
    fn resolve_escape_deadline(&mut self) {
        let Some(o)=self.objective.clone() else {return;};
        let Some(deadline)=o.escape_by else {return;};
        if self.outcome.is_some() || self.time<deadline {return;}
        let resumed=self.time;
        self.time=deadline;
        if self.rescue.is_some() {
            self.decide(o.attacker, "The rescue gate closed before extraction".into());
            self.time = resumed;
            return;
        }
        // A clock with nobody to arrive is a relief force on its way: the defender holds out.
        if o.defeat.is_none() {
            let reason=if o.prize_taken {"Relief arrived before the raider withdrew".to_string()} else {format!("Relief arrived: the {} held",o.name)};
            self.decide(o.defender,reason);
            self.time=resumed;
            return;
        }
        let inside=o.defeat.and_then(|id| self.bodies.get(id.0 as usize))
            .and_then(|b| b.trajectory.state_at(deadline))
            .is_some_and(|s| (s.pos-o.center).length()<o.radius);
        let name=o.defeat.and_then(|id| self.bodies.get(id.0 as usize).map(|b| b.name.clone()))
            .unwrap_or_else(|| "The quarry".into());
        if inside {self.decide(o.attacker, format!("{name} reached the {}", o.name));}
        else {self.decide(o.defender, format!("{name} missed the {}", o.name));}
        self.time=resumed;
    }

    fn alert(&mut self, faction: Option<FactionId>, kind: AlertKind) {
        self.alerts.push(Alert { t: self.time, faction, kind });
    }

    fn decide(&mut self, winner: FactionId, reason: String) {
        if self.outcome.is_none() {
            self.outcome = Some(Outcome { winner, t: self.time, reason });
            self.alert(None, AlertKind::GameOver);
        }
    }

    /// Energy lands on a body: a raised screen stores what it can, the hull takes the
    /// rest, and the ship is lost once the hull has taken too much.
    fn deliver(&mut self, id: BodyId, t: f64, energy_j: f64, payload: Payload, missile: BodyId) {
        self.deliver_aimed(id,t,energy_j,payload,missile,weapon_fit::BeamAim::Hull);
    }
    /// A hit, with the aim its beam was fired on. Missiles and unaimed beams are `Hull`.
    /// Nothing here passes the screens: an aim changes only what the energy does behind them.
    fn deliver_aimed(&mut self, id: BodyId, t: f64, energy_j: f64, payload: Payload, missile: BodyId, aim: weapon_fit::BeamAim) {
        let group=aim.systems();
        let energy_j=if group.is_empty() {energy_j} else {energy_j*BEAM_AIMED_ENERGY_FRACTION.value};
        self.debug_note("DAMAGE",format!("event_time={t:.6} target={id:?} source={missile:?} payload={payload:?} energy_j={energy_j}"));
        let b = &mut self.bodies[id.0 as usize];
        if !b.alive_at(t) {
            return;
        }
        b.advance_thermal(t);
        let room=SCREEN_CAPACITY_J.value*b.ship_class.map_or(1.0,|c|c.protection())*b.screen_available();
        let missile_hit=payload!=Payload::Beam;
        let leak_chance=if missile_hit {crate::damage::MISSILE_SCREEN_LEAK_CHANCE} else {crate::damage::SCREEN_LEAK_CHANCE};
        let leak=if room>0.0 && energy_j>=1e6 && self.rng.uniform()<leak_chance {energy_j*if missile_hit {crate::damage::MISSILE_SCREEN_LEAK_FRACTION} else {crate::damage::SCREEN_LEAK_FRACTION}} else {0.0};
        let screened_j=(energy_j-leak).min(room);
        let capacity=SCREEN_CAPACITY_J.value*b.ship_class.map_or(1.0,|c|c.protection());
        if capacity>0.0 {b.thermal.field=(b.thermal.field-screened_j/capacity).max(0.0);}
        // The screen's stored joules are unchanged. The shared tank feels a full rated screen as a third of its hour.
        b.thermal.absorb(screened_j*screen_heat_multiplier());
        let installed=b.installed_systems();
        let before=b.damage;
        let through=energy_j-screened_j;
        let mut casualty=if aim==weapon_fit::BeamAim::Heat {
            // Laid wide to warm, not to hole: what the screens do not take goes into the heat tank.
            b.thermal.absorb(through);None
        } else if group.is_empty() {b.damage.penetrate(through,&installed,&mut self.rng)}
        else {b.damage.penetrate_aimed(through,&installed,&mut self.rng,group,BEAM_AIMED_SYSTEM_FACTOR.value,BEAM_AIMED_BIAS.value)};
        // A missile's rare screen puncture also shocks one installed component.
        if missile_hit && leak/crate::damage::JOULES_PER_HP>=b.damage.hull_max*crate::damage::CRITICAL_MIN_HULL_FRACTION && casualty.is_none() {casualty=b.damage.hit_system(&installed,&mut self.rng);}
        b.advance_thermal(t); // Clamp charge immediately after a subsystem casualty.
        b.hull_j=(b.damage.hull_max-b.damage.hull)*crate::damage::JOULES_PER_HP;
        let (faction, lost) = (b.faction, b.damage.hull<=0.0 || b.damage.state(crate::damage::System::Power)==crate::damage::Condition::Destroyed);
        let pos = b.trajectory.state_at(t).unwrap().pos;
        let damage=b.damage;
        let mut parts=vec![];
        if screened_j>0.0 {parts.push(format!("SCREENS ABSORBED {:.2} TJ",screened_j/1e12));}
        if aim==weapon_fit::BeamAim::Heat && through>0.0 {parts.push(format!("HEAT +{:.2} TJ",through/1e12));}
        if before.armour>damage.armour {parts.push(format!("ARMOUR -{:.2}",before.armour-damage.armour));}
        if before.hull>damage.hull {parts.push(format!("HULL -{:.2}",before.hull-damage.hull));}
        for system in crate::damage::System::ALL {
            if before.state(system)!=damage.state(system) {parts.push(format!("{} {}",system.code(),if damage.state(system)==crate::damage::Condition::Destroyed {"DESTROYED"} else {"DAMAGED"}));}
        }
        let summary=parts.join(" · ");
        self.debug_note("DAMAGE_STATE",format!("target={id:?} hull={} armour={} leak_j={leak} system_hit={casualty:?}",damage.hull,damage.armour));
        self.debug_note("DAMAGE_DETAIL",format!("event_time={t:.6} target={id:?} {summary}"));
        self.record_combat_damage(t, pos, CombatKind::Impact, Some(id), Some(faction),Some((summary,refinements::impact_strength(&before,&damage))));
        if self.bodies[missile.0 as usize].missile.is_some_and(|m|m.target_body==id) {
            self.record_combat(t,pos,CombatKind::MissileHit,Some(missile),None);
        }
        self.hits.push(Hit { body: id, t, payload, missile, energy_j, screened_j,
            hull_damage:before.hull-damage.hull,armour_damage:before.armour-damage.armour,system_hit:casualty });
        if lost {
            let cause = if self.bodies[missile.0 as usize].kind == BodyKind::Ship {
                LossCause::ShipBeam { shooter: missile }
            } else { LossCause::Missile { payload, missile } };
            self.destroy(id, t, cause);
        } else {
            if matches!(self.bodies[id.0 as usize].jump,Some(jump::JumpState::Spooling {..}))
                && self.bodies[id.0 as usize].operating_effectiveness(crate::damage::System::Jump)<=0.0 {
                let _=self.cancel_jump(id);
            }
            self.guide(id);
            self.delay_alert(id, t, AlertKind::Hit(id));
        }
    }


    /// Request buildup or collapse; thermal integration preserves stored energy.
    pub fn set_screen(&mut self, id: BodyId, up: bool) -> Result<(), OrderError> {
        if up {self.ensure_not_jumping(id)?;}
        if !self.live_body_mut(id)?.has_screen { return Err(OrderError::Unarmed); }
        if up && self.live_body_mut(id)?.operating_effectiveness(crate::damage::System::Screens)==0.0 {return Err(OrderError::PowerOrHeat);}
        if up {self.set_emcon(id, false)?;}
        let t=self.time;
        let b=self.live_body_mut(id)?;
        b.advance_thermal(t);
        b.controls.screens=if up {controls::Mode::On} else {controls::Mode::Off};
        b.controls.screens_latched=up;
        b.screen_up = up;
        if !up {b.thermal.field=0.0;}
        Ok(())
    }

    /// A body stops existing at `t`.
    fn destroy(&mut self, id: BodyId, t: f64, cause: LossCause) {
        if self.bodies[id.0 as usize].trajectory.end().is_some_and(|end|end<=t) {return;}
        self.probability_flights.remove(&id);
        self.debug_note("LOSS",format!("event_time={t:.6} body={id:?} cause={cause:?}"));
        let b = &mut self.bodies[id.0 as usize];
        let at = b.trajectory.state_at(t).map(|s| s.pos);
        // Catastrophic loss releases remaining stored field/electrical/thermal
        // energy into the destruction flash, rather than deleting the reservoirs.
        let departure=matches!(cause,LossCause::Withdrawn|LossCause::Surrendered);
        if !departure {b.thermal.radiated_j += b.thermal.capacitor_j + b.thermal.heat_j;
        b.thermal.capacitor_j = 0.0;
        b.thermal.heat_j = 0.0;
        b.thermal.field = 0.0;}
        b.jump=None;b.withdrawing=false;
        b.trajectory.terminate(t);
        b.autopilot = None;
        let (faction, name) = (b.faction, b.name.clone());
        // An interceptor has one mission, not a second attack or an orphaned
        // coast. Retire it with its target; observers still see causal telemetry.
        let orphaned:Vec<_>=self.bodies.iter().enumerate().filter(|(_,b)|
            b.alive_at(t) && b.trajectory.end().is_none_or(|end|end>t) && b.interceptor.is_some_and(|i|i.target==id))
            .map(|(i,_)|BodyId(i as u32)).collect();
        for interceptor in orphaned {
            self.debug_note("INTERCEPT_RETIRE",format!("missile={interceptor:?} target={id:?} reason=target_destroyed"));
            self.destroy(interceptor,t,LossCause::Expended);
        }
        self.losses.push(Loss { body: id, t, cause });
        if let Some(at) = at {
            self.record_combat(t, at, match cause {LossCause::Withdrawn=>CombatKind::Withdrawn,LossCause::Surrendered=>CombatKind::Surrendered,LossCause::Expended=>CombatKind::Expended,_=>CombatKind::Destroyed}, Some(id), Some(faction));
        }
        self.retire_tracked_missile(id,t);
        // A decoy lost is a decoy doing its job, not a ship lost.
        if cause != LossCause::Expended && !self.bodies[id.0 as usize].decoy {
            self.delay_alert(id, t, AlertKind::ShipLost(id));
        }
        if let Some(o) = self.objective.clone() {
            let side=self.bodies[id.0 as usize].faction;
            let armed=|faction:FactionId| self.bodies.iter().any(|b| b.faction==faction && b.kind==BodyKind::Ship && b.armed && b.alive_at(t));
            let other=if side==o.attacker {o.defender} else {o.attacker};
            let mut clear_defeat=false;
            let mut take_prize=false;
            let protect_lives=o.protect!=id && self.bodies.get(o.protect.0 as usize).is_some_and(|b|b.alive_at(t));
            let winner=if o.player==Some(id) {
                    if departure && o.extract && o.prize_taken {Some(o.attacker)}
                    else if matches!(cause,LossCause::Withdrawn) && o.disengage_wins {Some(side)}
                    // Escort and Convoy keep going while a different protect ship is still alive.
                    else if protect_lives {None}
                    else {Some(other)}
                } else if o.prize==Some(id) {
                    if o.extract && !departure {take_prize=true;None} else {Some(o.attacker)}
                } else if o.defeat==Some(id) {
                    if departure && o.withdrawal_continues {clear_defeat=true;None}
                    // A completed withdrawal is the quarry's escape. Giving up is not.
                    else if matches!(cause,LossCause::Withdrawn) && o.escape_at_center {Some(o.attacker)}
                    else {Some(o.defender)}
                // The ship being escorted is what the scenario is about: its loss decides, whoever else is still fighting.
                } else if o.prize.is_none() && !o.prize_taken && o.protect==id {Some(o.attacker)}
                else if o.wipe && side==o.attacker && !armed(o.attacker) {Some(o.defender)}
                else if o.wipe && side==o.defender && !armed(o.defender) {Some(o.attacker)}
                else {None};
            if take_prize && let Some(goal)=self.objective.as_mut() {goal.prize=None;goal.prize_taken=true;}
            if clear_defeat && let Some(goal)=self.objective.as_mut() {goal.defeat=None;}
            if let Some(winner)=winner {
                let reason=match cause {LossCause::Withdrawn=>"withdrew from combat",LossCause::Surrendered=>"surrendered",_=>"was destroyed"};
                if departure {
                    if self.outcome.is_none() {self.outcome_exit=Some(id);self.outcome=Some(Outcome {winner,t:self.time,reason:format!("{name} {reason}")});}
                } else {self.decide(winner, format!("{name} {reason}"));}
            }
        }
    }

    /// Has the protected body reached the objective?
    fn check_objective(&mut self, id: BodyId) {
        // Rescue checks pickups and the gate together on the one-second tactical clock.
        if self.rescue.is_some() { return; }
        let Some(o) = self.objective.clone() else { return };
        if self.outcome.is_some() { return; }
        let Some(s) = self.bodies[id.0 as usize].trajectory.state_at(self.time) else { return };
        if o.escape_at_center && o.defeat==Some(id) && (s.pos-o.center).length()<o.radius {
            let name=self.bodies[id.0 as usize].name.clone();
            self.decide(o.attacker, format!("{name} reached the {}", o.name));
            return;
        }
        // Extract keeps the player from winning by flying into the prize's radius after it is gone.
        // An escorted ship that is not the flagship wins by arriving, even with the hunter still alive.
        let hunted_flagship=o.defeat.is_some() && o.player==Some(o.protect);
        if o.extract || hunted_flagship || o.prize.is_some() || o.wipe || o.protect != id { return; }
        if (s.pos - o.center).length() < o.radius {
            let name=self.bodies[id.0 as usize].name.clone();
            self.decide(o.defender, format!("{name} reached the {}", o.name));
        }
    }

    /// Check the last step for surface contact, then commit the next gravity sample.
    fn step(&mut self, id: BodyId) {
        let t = self.time;
        let i = id.0 as usize;
        let t_prev = self.last_step[i];
        let b = &mut self.bodies[i];
        let (Some(a), Some(s)) = (b.trajectory.state_at(t_prev), b.trajectory.state_at(t)) else { return };
        if t > t_prev
            && let Some((celestial, ti)) = self.system.impact(a.pos, s.pos, t_prev, t)
        {
            self.destroy(id, ti, LossCause::Impact(celestial));
            return;
        }
        self.check_objective(id);
        let b = &mut self.bodies[i];
        let dt = self.system.step_size(s.pos, t);
        let thrust = b.trajectory.last().thrust;
        // A station keeps station. Left to fall, the lunar one reached the Moon in a day and a half.
        let g = if b.kind==BodyKind::Station {Vec2::ZERO} else {self.system.step_gravity(s, thrust, t, dt)};
        b.trajectory.push(t, thrust, g).expect("steps advance in time");
        self.last_step[i] = t;
        self.scheduler.schedule(t + dt, Event::Step(id,self.bodies[i].step_generation));
    }

    /// The contact a faction files light from `body` under, given when that light left it.
    /// A ship that released a decoy is a new contact only in light emitted after the release:
    /// what left it earlier is still on its way to watchers, and still belongs to the track
    /// the decoy inherited. So the hand-over reaches each watcher at light speed.
    fn contact_at(&mut self, f: FactionId, body: BodyId, emitted: f64) -> ContactId {
        let inherited=self.releases.iter().filter(|(ship,_,at)|*ship==body && emitted<*at)
            .min_by(|a,b|a.2.total_cmp(&b.2)).map(|(_,decoy,_)|*decoy);
        if let Some(decoy)=inherited && let Some(contact)=self.association.get(&(f,decoy)) {return *contact;}
        self.contact_id(f,body)
    }

    fn contact_id(&mut self, f: FactionId, body: BodyId) -> ContactId {
        if let Some(c)=self.association.get(&(f,body)) {return *c;}
        let next = ContactId(self.association.keys().filter(|(ff, _)| *ff == f).count() as u32 + 1);
        self.association.insert((f,body),next);
        self.reverse_association.insert((f,next),body);
        next
    }

    /// Scenario briefing only: a supplied initial solution from historical light,
    /// not an ongoing truth feed. Ordinary sensing takes over after setup.
    pub(crate) fn seed_debug_contact(&mut self, observer:BodyId,target:BodyId)->ContactId {
        assert_eq!(self.time,0.0,"briefings belong to initial scenario setup");
        let faction=self.bodies[observer.0 as usize].faction;
        let contact=self.contact_id(faction,target);
        {
            let received=0.0;
            let origin=self.state(observer,received).unwrap().pos;
            let trajectory=&self.bodies[target.0 as usize].trajectory;
            let (emitted,seen)=retarded_state(trajectory,origin,received).unwrap();
            let rel=seen.pos-origin;
            let picture=self.perceptions.get_mut(&faction).unwrap();
            picture.ingest(Observation {detection:crate::sensors::DetectionLevel::Resolved,contact,sensor:observer,origin,emitted_at:emitted,
                sensor_received_at:received,decider_received_at:received,source:Source::Emission,snr:9.0,
                measurement:Measurement::Bearing {bearing:bearing_of(rel),sigma:0.002}},&self.system);
        }
        contact
    }

    fn state(&self, id: BodyId, t: f64) -> Option<State> {
        self.bodies[id.0 as usize].trajectory.state_at(t)
    }


    /// Look again at light that has already arrived. Construction samples once, before later platform history exists.
    pub(crate) fn sample_arriving_light(&mut self) {
        self.sensor_frame();
    }

    /// Keep the measuring ship's own fix. The flagship hears about it later, at c.
    fn note_local(&mut self, obs: &Observation) {
        let sensor = obs.sensor;
        let Some(body) = self.bodies.get(sensor.0 as usize) else { return };
        if !matches!(body.kind, BodyKind::Ship | BodyKind::Station) { return; }
        let faction = body.faction;
        let mut local = *obs;
        local.decider_received_at = local.sensor_received_at;
        let sys = &self.system;
        self.local_pictures.entry(sensor).or_insert_with(|| Perception::new(faction)).ingest(local, sys);
    }

    fn sensor_frame(&mut self) {
        let mut timer=self.profile.as_ref().map(|_|std::time::Instant::now());
        let t = self.time;
        let t_prev = self.last_frame;
        self.last_frame = t;
        let mut reports: Vec<Observation> = vec![];

        // Pings in flight reaching bodies: echoes start back, targets may see the ping.
        let mut pings = std::mem::take(&mut self.pings);
        // Most fronts are still short of most receivers; one state per body settles those.
        let mut present = Present::new(t);
        for ping in &mut pings {
            let emitter_faction = self.bodies[ping.emitter.0 as usize].faction;
            let mut still = vec![];
            for &target in &ping.pending {
                let traj = &self.bodies[target.0 as usize].trajectory;
                if traj.end().is_some_and(|e| e < t_prev) {
                    continue;
                }
                if present.short(&self.bodies, target, &ping.front) {
                    still.push(target);
                    continue;
                }
                let Some(t_hit) = ping.front.arrival(traj, t_prev, t) else {
                    still.push(target);
                    continue;
                };
                let rx = traj.state_at(t_hit).expect("alive at arrival").pos;
                if self.system.occluder(ping.front.origin, ping.front.t_emit, rx, t_hit).is_some() {
                    continue;
                }
                let target_faction = self.bodies[target.0 as usize].faction;
                if target_faction == emitter_faction {
                    continue;
                }
                let out_km = ping.front.radius_at(t_hit);
                if ping.search_heading.is_none_or(|heading|out_km<=MISSILE_ACTIVE_RANGE_LS*crate::units::LIGHT_SECOND && missile::in_search_cone(heading,rx-ping.front.origin)) {
                    self.echoes.push(Echo { target,emitter: ping.emitter, front: Front { origin: rx, t_emit: t_hit }, out_km, power_w: ping.power_w });
                }
                if let Some((measurement, snr)) = sensors::receive_measurement_scaled(
                        self.bodies[target.0 as usize].sensors,
                        ping.signature_w / (1.0 + self.bodies[target.0 as usize].thermal.emission() / SCREEN_GLARE_W.value), out_km, bearing_of(ping.front.origin - rx),self.bodies[target.0 as usize].sensor_effectiveness(), &mut self.rng,
                    ) {
                    // A missile seeker pulse is not a ship ping. A range the listener
                    // actually measured is a firing solution; class stays off this report.
                    if self.bodies[ping.emitter.0 as usize].kind==BodyKind::Missile {continue;}
                    let detection=match measurement {
                        Measurement::BearingRange {..}=>sensors::DetectionLevel::Resolved,
                        Measurement::Bearing {..}=>sensors::DetectionLevel::Bearing,
                    };
                    reports.push(Observation {detection,
                        contact: self.contact_at(target_faction, ping.emitter, ping.front.t_emit),
                        sensor: target,
                        origin: rx,
                        emitted_at: ping.front.t_emit,
                        sensor_received_at: t_hit,
                        decider_received_at: f64::NAN,
                        measurement,
                        snr,
                        source: Source::Ping,
                    });
                }
            }
            ping.pending = still;
        }
        pings.retain(|p| !p.pending.is_empty() && p.front.radius_at(t) < MAX_FRONT_RADIUS_KM);
        self.pings = pings;
        self.profile_sensor_part(&mut timer,0);

        // Echoes returning to their pinger.
        let echoes = std::mem::take(&mut self.echoes);
        for echo in echoes {
            let emitter = &self.bodies[echo.emitter.0 as usize];
            if emitter.trajectory.end().is_some_and(|e| e < t_prev) {
                continue;
            }
            if present.short(&self.bodies, echo.emitter, &echo.front) {
                if echo.front.radius_at(t) < MAX_FRONT_RADIUS_KM {
                    self.echoes.push(echo);
                }
                continue;
            }
            let Some(t_rx) = echo.front.arrival(&emitter.trajectory, t_prev, t) else {
                if echo.front.radius_at(t) < MAX_FRONT_RADIUS_KM {
                    self.echoes.push(echo);
                }
                continue;
            };
            let rx = self.state(echo.emitter, t_rx).expect("alive at arrival").pos;
            if self.system.occluder(echo.front.origin, echo.front.t_emit, rx, t_rx).is_some() {
                continue;
            }
            let back_km = echo.front.radius_at(t_rx);
            let receiver = &self.bodies[echo.emitter.0 as usize];
            if !receiver.sensors.active || receiver.operating_effectiveness(crate::damage::System::Active)==0.0 { continue; }
            let snr = sensors::echo_intensity(echo.power_w, echo.out_km, back_km) / ACTIVE_NOISE_FLOOR.value
                / (1.0 + receiver.thermal.emission() / SCREEN_GLARE_W.value)
                * if matches!(receiver.kind,BodyKind::Probe|BodyKind::Missile) { PROBE_SENSOR_FACTOR.value } else { 1.0 };
            let ship_target=matches!(self.bodies[echo.target.0 as usize].kind,BodyKind::Ship|BodyKind::Station);
            let missile_target=self.bodies[echo.target.0 as usize].kind==BodyKind::Missile;
            let deterministic=ship_target || missile_target;
            let detection=if missile_target {
                let reach=MISSILE_PING_LS.value*crate::units::LIGHT_SECOND*receiver.sensor_rating()/100.0
                    *receiver.operating_effectiveness(crate::damage::System::Active);
                if echo.out_km.max(back_km)<=reach {sensors::DetectionLevel::Resolved} else {sensors::DetectionLevel::None}
            } else if ship_target {
                self.through_terrain(self.detect_ship(echo.emitter,echo.target,echo.front.t_emit,echo.out_km.max(back_km),true),echo.emitter,rx,echo.front.origin,t_rx,true)
            } else if sensors::echo_resolvable(snr) {sensors::DetectionLevel::Resolved} else {sensors::DetectionLevel::Bearing};
            let resolved=detection>=sensors::DetectionLevel::Resolved;
            if detection==sensors::DetectionLevel::None || (!deterministic && (snr<9.0 || (!resolved && !sensors::detected(snr, &mut self.rng)))) {
                continue;
            }
            // Which body reflected it is truth; the report carries only the contact id.
            let faction = self.bodies[echo.emitter.0 as usize].faction;
            let target=echo.target;
            let m = sensors::measure_echo(bearing_of(echo.front.origin - rx), back_km, if deterministic {1e12} else {snr}, &mut self.rng);
            if !resolved && detection!=sensors::DetectionLevel::Approximate {
                reports.push(Observation {detection:crate::sensors::DetectionLevel::Resolved,
                    contact:self.contact_at(faction,target,echo.front.t_emit),sensor:echo.emitter,origin:rx,
                    emitted_at:echo.front.t_emit,sensor_received_at:t_rx,decider_received_at:f64::NAN,
                    measurement:Measurement::Bearing {bearing:m.bearing,sigma:m.sigma_bearing},snr,source:Source::Echo,
                });
                continue;
            }
            // A returned echo is available locally before its report reaches the
            // frigate. Never substitute a current target truth state for the fix.
            if let Some(ms)=self.bodies[echo.emitter.0 as usize].missile.as_mut()
                && ms.target_body==target && resolved {
                let pos=rx+Vec2::new(m.bearing.cos(),m.bearing.sin())*m.range;
                if ms.local_fix.is_none_or(|fix|echo.front.t_emit>fix.t) {
                    let prior=ms.local_fix.map_or(Vec2::ZERO,|fix|fix.vel);
                    ms.local_fix=Some(sensors::SeekerFix::update(ms.local_fix,echo.front.t_emit,pos,prior));
                    ms.seeker=Some(Seeker::update(ms.seeker,t_rx,m.bearing));
                }
            }
            reports.push(Observation {detection,
                contact: self.contact_at(faction, target, echo.front.t_emit),
                sensor: echo.emitter,
                origin: rx,
                emitted_at: echo.front.t_emit,
                sensor_received_at: t_rx,
                decider_received_at: f64::NAN,
                measurement: if detection==sensors::DetectionLevel::Approximate {
                    sensors::ship_measurement(detection,back_km,bearing_of(echo.front.origin-rx),self.historical_ef(target,echo.front.t_emit))
                } else {Measurement::BearingRange {
                    bearing: m.bearing,
                    sigma_bearing: m.sigma_bearing,
                    range: m.range,
                    sigma_range: m.sigma_range,
                }},
                snr,
                source: Source::Echo,
            });
        }

        // Passive: each live ship looks for the light now arriving from foreign bodies.
        self.profile_sensor_part(&mut timer,1);
        let mut probe_ping=Vec::new();
        for si in 0..self.bodies.len() {
            let sensor = BodyId(si as u32);
            let s = &self.bodies[si];
            if !s.alive_at(t) || s.missile.is_some() {
                continue;
            }
            let Some(me) = s.trajectory.state_at(t) else { continue };
            let faction = s.faction;
            let suite=s.sensors;
            let glare = 1.0 + s.thermal.emission() / SCREEN_GLARE_W.value;
            let sensor_is_probe=s.kind==BodyKind::Probe;
            let sensitivity = if matches!(s.kind,BodyKind::Probe|BodyKind::Missile) { PROBE_SENSOR_FACTOR.value } else { 1.0 };
            let effectiveness=s.sensor_effectiveness();
            let eccm=s.operating_effectiveness(crate::damage::System::Eccm);
            for ti in 0..self.bodies.len() {
                let b = &self.bodies[ti];
                if b.faction == faction {
                    continue;
                }
                let Some((t_e, src)) = retarded_state(&b.trajectory, me.pos, t) else { continue };
                if self.system.occluder(src.pos, t_e, me.pos, t).is_some() {
                    continue;
                }
                let thrust = b.trajectory.thrust_at(t_e).unwrap_or(Vec2::ZERO);
                let range = (src.pos - me.pos).length();
                // Knowing the launcher does not reveal a distant salvo. Once seen,
                // a marker persists through cruise via refresh_resolved_missiles.
                if b.kind==BodyKind::Missile && range>MISSILE_SIGHT_LS.value*crate::units::LIGHT_SECOND {continue;}
                let countermeasures=(1.0+eccm)/(1.0+self.historical_ecm(BodyId(ti as u32),t_e));
                let measured=if matches!(b.kind,BodyKind::Ship|BodyKind::Station) {
                    let ef=self.historical_ef(BodyId(ti as u32),t_e);
                    let level=self.detect_ship(BodyId(si as u32),BodyId(ti as u32),t_e,range,false);
                    let level=self.through_terrain(level,BodyId(si as u32),me.pos,src.pos,t,false);
                    if level==sensors::DetectionLevel::None && !self.reverse_association.values().any(|id|*id==BodyId(ti as u32)) {continue;}
                    Some((sensors::ship_measurement(level,range,bearing_of(src.pos-me.pos),ef),100.0,level))
                } else {sensors::receive_measurement_scaled(
                    sensors::SensorSuite {direction_finding:suite.direction_finding && b.kind!=BodyKind::Missile,..suite},
                    (emission_w(b.kind,b.baseline_emission_factor,thrust) + self.thermal_emission(BodyId(ti as u32), t_e))
                        * sensitivity * countermeasures / glare, range, bearing_of(src.pos - me.pos),effectiveness, &mut self.rng,
                ).map(|(m,snr)|(m,snr,if matches!(m,Measurement::BearingRange {..}) {sensors::DetectionLevel::Resolved} else {sensors::DetectionLevel::Bearing}))};
                let Some((measurement,snr,detection))=measured else {continue;};
                if b.kind==BodyKind::Missile && matches!(measurement,Measurement::Bearing {..}) {continue;}
                if sensor_is_probe
                    && matches!(detection,sensors::DetectionLevel::Bearing|sensors::DetectionLevel::Approximate)
                    && matches!(b.kind,BodyKind::Ship|BodyKind::Station) {
                    probe_ping.push(sensor);
                }
                reports.push(Observation {detection,
                    contact: self.contact_at(faction, BodyId(ti as u32), t_e),
                    sensor,
                    origin: me.pos,
                    emitted_at: t_e,
                    sensor_received_at: t,
                    decider_received_at: f64::NAN,
                    measurement,
                    snr,
                    source: Source::Emission,
                });
            }
        }

        probe_ping.sort();
        probe_ping.dedup();
        for id in probe_ping {
            if self.bodies[id.0 as usize].probe_ping_at<=t && self.ping(id) {
                self.bodies[id.0 as usize].probe_ping_at=t+PROBE_PING_INTERVAL_S.value;
            }
        }
        self.ping_emissions.retain(|(id, front)| (t - front.t_emit) * crate::units::C / 2.0 < sensors::ping_range(sensors::REFERENCE_EF)*self.bodies[id.0 as usize].sensor_rating()/100.0);
        self.hidden_ping_circles.retain(|(id,bits)| (t-f64::from_bits(*bits))*crate::units::C/2.0<sensors::ping_range(sensors::REFERENCE_EF)*self.bodies[id.0 as usize].sensor_rating()/100.0);
        self.profile_sensor_part(&mut timer,2);

        // Route reports to each faction's decider: directly, or by laser relay at c.
        for obs in reports {
            let obs = self.bias_observation(obs);
            self.note_local(&obs);
            let faction = self.bodies[obs.sensor.0 as usize].faction;
            let front = Front { origin: self.state(obs.sensor, obs.sensor_received_at).unwrap().pos, t_emit: obs.sensor_received_at };
            self.relays.push(Relay { faction, front, obs });
        }
        let relays = std::mem::take(&mut self.relays);
        let mut delivered = vec![];
        // Nothing in this loop moves a ship, so each faction's command ship is found and placed once.
        let mut command: Vec<(FactionId, Option<BodyId>, Option<State>)> = vec![];
        for mut r in relays {
            let known = match command.iter().find(|c| c.0 == r.faction) {
                Some(c) => (c.1, c.2),
                None => {
                    let decider = self.decider(r.faction, t);
                    let now = decider.map(|d| &self.bodies[d.0 as usize].trajectory).filter(|tr| tr.unbroken()).and_then(|tr| tr.state_at(t));
                    command.push((r.faction, decider, now));
                    (decider, now)
                }
            };
            let Some(decider) = known.0 else { continue };
            if decider == r.obs.sensor {
                r.obs.decider_received_at = r.obs.sensor_received_at;
                delivered.push(r.obs);
                continue;
            }
            if known.1.is_some_and(|now| r.front.short_of(now, t)) {
                self.relays.push(r);
                continue;
            }
            let traj = &self.bodies[decider.0 as usize].trajectory;
            let lo = t_prev.max(r.front.t_emit);
            match r.front.arrival(traj, lo, t) {
                Some(t_arr) => {
                    let rx = traj.state_at(t_arr).unwrap().pos;
                    // A blocked laser link loses the report.
                    if self.system.occluder(r.front.origin, r.front.t_emit, rx, t_arr).is_none() {
                        r.obs.decider_received_at = t_arr;
                        delivered.push(r.obs);
                    }
                }
                None => self.relays.push(r),
            }
        }
        delivered.sort_by(|a, b| a.decider_received_at.total_cmp(&b.decider_received_at));
        self.profile_sensor_part(&mut timer,3);
        for obs in delivered {
            let faction = self.bodies[obs.sensor.0 as usize].faction;
            if self.decider(faction,t).is_none_or(|id|self.bodies[id.0 as usize].operating_effectiveness(crate::damage::System::Mind)==0.0) {continue;}
            self.observe_damage(&obs);
            self.observe_launch_flare(faction, &obs);
            if obs.detection > crate::sensors::DetectionLevel::None {self.note_sighting(faction, obs.contact, obs.decider_received_at, obs.detection);}
            let sys = &self.system;
            if let Some(p) = self.perceptions.get_mut(&faction) {
                let new = obs.detection != sensors::DetectionLevel::None
                    && (self.refinement.lost_tracks.remove(&(faction, obs.contact))
                        || !p.contacts.contains_key(&obs.contact));
                p.ingest(obs, sys);
                if obs.source == Source::Ping {
                    let tr = p.contacts.get(&obs.contact).and_then(|c| c.track.as_ref());
                    let (bearing,pos,radius) = match obs.measurement {
                        Measurement::Bearing { bearing, .. } => (bearing, tr.map(|tr| tr.at(obs.emitted_at,sys).pos()),
                            tr.map_or(0.0,|tr| 2.0*tr.pos_cov()[0][0].max(tr.pos_cov()[1][1]).sqrt())),
                        Measurement::BearingRange { bearing, range, sigma_range, sigma_bearing } =>
                            (bearing,Some(obs.origin+Vec2::new(bearing.cos(),bearing.sin())*range),2.0*sigma_range.max(range*sigma_bearing)),
                    };
                    let sighting=crate::session::PingSighting { contact:obs.contact,emitted_at:obs.emitted_at,
                        received_at:obs.decider_received_at,pos,vel:tr.map_or(Vec2::ZERO,|tr| tr.vel()),initial_radius:radius,
                        observer:obs.origin,bearing };
                    self.refinement.record_ping(faction,sighting);
                }
                if new {
                    self.alerts.push(Alert { t, faction: Some(faction), kind: AlertKind::NewContact(obs.contact) });
                }
            }
        }

        // Each ship re-plans using its own delivered fire-control picture.
        for i in 0..self.bodies.len() {
            self.guide(BodyId(i as u32));
        }
        self.profile_sensor_part(&mut timer,4);
    }

    fn profile_sensor_part(&mut self,timer:&mut Option<std::time::Instant>,part:usize) {
        if let (Some(profile),Some(start))=(&mut self.profile,timer.as_mut()) {
            profile.sensor_parts[part]+=start.elapsed().as_secs_f64();
            *start=std::time::Instant::now();
        }
    }

}

struct SimulationProfile {seconds:[f64;6],events:[u64;6],sensor_parts:[f64;5],since:std::time::Instant,total:std::time::Instant}
impl Default for SimulationProfile {fn default()->Self {Self {seconds:[0.0;6],events:[0;6],sensor_parts:[0.0;5],since:std::time::Instant::now(),total:std::time::Instant::now()}}}

/// Isotropic emission of a body of `kind` thrusting at `thrust`.
fn emission_w(kind: BodyKind, baseline_factor:f64, thrust: Vec2) -> f64 {
    sensors::platform_emission_w(kind==BodyKind::Missile,baseline_factor,thrust,0.0)
}

/// A trajectory that has held `thrust` under gravity for `history_s` and arrives at
/// `state` at `t = 0`. History is integrated backwards, then committed forwards with
/// the same stepping the world uses, so it is self-consistent.
fn ballistic_history(sys: &System, state: State, thrust: Vec2, history_s: f64) -> Trajectory {
    let mut s = state;
    let mut t = 0.0;
    while t > -history_s {
        let dt = sys.step_size(s.pos, t).min(t + history_s);
        // Midpoint rule, stepping backwards in time.
        let a = thrust + sys.gravity(s.pos - s.vel * (0.5 * dt), t - 0.5 * dt);
        s = crate::kinematics::advance(s, a, -dt);
        t -= dt;
    }
    let mut traj = Trajectory::new(t, s);
    let mut tt = t;
    while tt < 0.0 {
        let cur = traj.state_at(tt).unwrap();
        let dt = sys.step_size(cur.pos, tt).min(-tt);
        let g = sys.step_gravity(cur, thrust, tt, dt);
        traj.push(tt, thrust, g).unwrap();
        tt += dt;
    }
    traj
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::celestial::{Celestial, CelestialKind, Orbit};
    use crate::missile::{Payload, Phase};
    use crate::units::{G0, LIGHT_SECOND};

    fn sun() -> System {
        System {
            bodies: vec![Celestial {
                name: "Sun".into(),
                kind: CelestialKind::Star,
                gm: 1.327_124_4e11,
                radius: 696_000.0,
                orbit: Orbit::Fixed(Vec2::ZERO),
            }],
        }
    }

    fn ship(name: &str, f: u8, pos: Vec2, vel: Vec2, thrust: Vec2) -> BodySpec {
        BodySpec { name: name.into(), kind: BodyKind::Ship, faction: FactionId(f), state: State { pos, vel }, thrust, magazine: 4 }
    }

    #[test]
    fn avoidance_pulls_a_diving_ship_out() {
        let dive = ship("Icarus", 0, Vec2::new(0.05 * AU, 0.0), Vec2::ZERO, Vec2::new(-10.0 * G0, 0.0));
        let mut w = World::new(sun(), vec![dive], 600.0, 1);
        w.advance_to(3.0 * 86_400.0);
        assert!(w.losses.is_empty(), "{:?}", w.losses);
        assert!(w.bodies[0].trajectory.state_at(3.0 * 86_400.0).is_some());
    }

    #[test]
    fn an_unavoidable_impact_is_fatal() {
        // 2,000 km above the surface, falling at 2,000 km/s: no 100 g burn can save it.
        let pos = Vec2::new(698_000.0, 0.0);
        let doomed = ship("Doomed", 0, pos, Vec2::new(-2_000.0, 0.0), Vec2::ZERO);
        let mut w = World::new(sun(), vec![doomed], 0.0, 1);
        assert!(w.bodies[0].avoidance.impossible);
        w.advance_to(60.0);
        assert_eq!(w.losses.len(), 1);
    }

    #[test]
    fn orbit_order_settles_into_a_circular_orbit() {
        let sys = crate::scenario::home_system();
        let p = sys.state(1, 0.0);
        let s = ship("Parker", 0, p.pos + Vec2::new(60_000.0, 0.0), p.vel + Vec2::new(4.0, 0.0), Vec2::ZERO);
        let mut w = World::new(sys, vec![s], 0.0, 1);
        w.set_orbit(BodyId(0), 1).unwrap();
        w.advance_to(86_400.0);
        let pl = w.system.state(1, w.time());
        let st = w.bodies[0].trajectory.state_at(w.time()).unwrap();
        let r = (st.pos - pl.pos).length();
        let vc = (w.system.bodies[1].gm / r).sqrt();
        assert!((r / 60_000.0 - 1.0).abs() < 0.03, "radius {r}");
        assert!(((st.vel - pl.vel).length() / vc - 1.0).abs() < 0.03, "circular speed");
        assert_eq!(w.bodies[0].autopilot.unwrap().status, AutopilotStatus::Holding);
    }

    #[test]
    fn follow_joins_one_lightsecond_alongside_and_mirrors_changed_burn() {
        let base=Vec2::new(2.0*AU,0.0);
        let mut w=World::new(sun(),vec![
            ship("Follower",0,base,Vec2::ZERO,Vec2::ZERO),
            ship("Leader",0,base+Vec2::new(5.0*LIGHT_SECOND,0.0),Vec2::new(0.0,30.0),Vec2::new(0.0,10.0*G0)),
        ],0.0,1);
        assert_eq!(w.set_follow(BodyId(0),BodyId(0)),Err(OrderError::InvalidTarget));
        assert_eq!(w.set_follow(BodyId(0),BodyId(2)),Err(OrderError::InvalidTarget));
        w.set_drive_limit(BodyId(0),G0).unwrap();
        w.set_follow(BodyId(0),BodyId(1)).unwrap();
        let Order::Follow {offset,..}=w.bodies[0].autopilot.unwrap().order else {panic!("follow order")};
        assert!((offset.length()-LIGHT_SECOND).abs()<1e-8);
        assert!(offset.x<0.0 && offset.y.abs()<1e-8);
        assert!((w.bodies[0].trajectory.last().thrust.length()-w.bodies[0].max_accel()).abs()<1e-8);
        for burn in [Vec2::new(0.0,10.0*G0),Vec2::new(5.0*G0,0.0),Vec2::ZERO] {
            w.set_thrust(BodyId(1),burn).unwrap();
            w.advance_to(w.time()+4.0*3600.0);
            let a=w.state(BodyId(0),w.time()).unwrap();
            let b=w.state(BodyId(1),w.time()).unwrap();
            assert!((a.pos-b.pos-offset).length()<0.02*LIGHT_SECOND,"formation error {}",(a.pos-b.pos-offset).length());
            assert!((a.vel-b.vel).length()<1.0,"velocity mismatch");
            assert!((w.bodies[0].trajectory.last().thrust-burn).length()<G0,"burn mismatch");
            assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::Holding);
        }
    }

    #[test]
    fn escort_screens_nearest_received_enemy_and_returns_to_formation() {
        let mut w=World::new(System {bodies:vec![]},vec![
            ship("Escort",0,Vec2::new(0.0,LIGHT_SECOND),Vec2::ZERO,Vec2::ZERO),
            ship("Charge",0,Vec2::ZERO,Vec2::ZERO,Vec2::ZERO),
            ship("Near",1,Vec2::new(20.0*LIGHT_SECOND,0.0),Vec2::ZERO,Vec2::ZERO),
            ship("Far",1,Vec2::new(-40.0*LIGHT_SECOND,0.0),Vec2::ZERO,Vec2::ZERO),
        ],0.0,91);
        let escort=BodyId(0);let charge=BodyId(1);let f=FactionId(0);
        w.set_alongside(escort,InterceptTarget::Own(charge)).unwrap();
        let fallback=w.bodies[0].trajectory.last().thrust;
        assert!(w.escort_screen_offset(escort,Vec2::ZERO).is_none());
        let mut contacts=vec![];
        for (body,bearing,range) in [(BodyId(2),0.0,20.0),(BodyId(3),std::f64::consts::PI,40.0)] {
            let c=w.contact_id(f,body);contacts.push(c);
            w.perceptions.get_mut(&f).unwrap().ingest(Observation {
                detection:sensors::DetectionLevel::Identity,contact:c,sensor:escort,origin:Vec2::ZERO,
                emitted_at:0.0,sensor_received_at:0.0,decider_received_at:0.0,
                measurement:Measurement::BearingRange {bearing,range:range*LIGHT_SECOND,sigma_bearing:1e-10,sigma_range:1e-5},
                snr:1e9,source:Source::Echo,
            },&w.system);
        }
        let offset=w.escort_screen_offset(escort,Vec2::ZERO).unwrap();
        assert!((offset-Vec2::new(10.0*LIGHT_SECOND,0.0)).length()<1.0);
        w.guide(escort);let screening=w.bodies[0].trajectory.last().thrust;
        assert!(screening.x>0.0);assert_ne!(screening,fallback);
        // Neither hidden position nor an unreceived death changes guidance.
        w.bodies[2].trajectory=crate::kinematics::Trajectory::new(0.0,State {pos:Vec2::new(-100.0*AU,0.0),vel:Vec2::ZERO});
        w.bodies[2].trajectory.terminate(0.0);
        w.guide(escort);assert_eq!(w.bodies[0].trajectory.last().thrust,screening);
        // A charge close to the estimated contact gets a midpoint, never an overshoot.
        let close=w.escort_screen_offset(escort,Vec2::new(16.0*LIGHT_SECOND,0.0)).unwrap();
        assert!((close-Vec2::new(2.0*LIGHT_SECOND,0.0)).length()<1.0);
        // Resolved nonships cannot draw the escort out of position.
        w.bodies[2].kind=BodyKind::Missile;
        assert!(w.escort_screen_offset(escort,Vec2::ZERO).unwrap().x<0.0);
        w.refinement.retired_contacts.insert((f,contacts[1]));
        assert!(w.escort_screen_offset(escort,Vec2::ZERO).is_none());
        w.guide(escort);assert_eq!(w.bodies[0].trajectory.last().thrust,fallback);
        w.bodies[2].kind=BodyKind::Ship;
        w.time=TRACK_STALE_S.value+1.0;
        assert!(w.escort_screen_offset(escort,Vec2::ZERO).is_none());
        w.perceptions.get_mut(&f).unwrap().contacts.clear();
        assert!(w.escort_screen_offset(escort,Vec2::ZERO).is_none());
    }

    // Keep the fixture reporting when a test spans more than one live window.
    fn repeat_fix(w: &mut World, contact: ContactId) {
        let p = w.perceptions.get_mut(&FactionId(0)).unwrap();
        let last = p.contacts[&contact].last;
        p.ingest(Observation {
            emitted_at: w.time, sensor_received_at: w.time, decider_received_at: w.time, ..last
        }, &w.system);
    }

    fn ingest_ahead(w:&mut World,target:BodyId,range:f64) {
        let f=FactionId(0);
        let contact=w.contact_id(f,target);
        w.perceptions.get_mut(&f).unwrap().ingest(Observation {
            detection:sensors::DetectionLevel::Identity,contact,sensor:BodyId(0),origin:Vec2::ZERO,
            emitted_at:0.0,sensor_received_at:0.0,decider_received_at:0.0,
            measurement:Measurement::BearingRange {bearing:0.0,range,sigma_bearing:1e-10,sigma_range:1e-3},
            snr:1e9,source:Source::Echo,
        },&w.system);
        w.advance_to(19.);
        repeat_fix(w, contact);
    }

    #[test]
    fn the_admirals_wing_stays_in_front_of_the_threat() {
        let mut w=World::new(System {bodies:vec![]},vec![
            ship("Admiral",0,Vec2::ZERO,Vec2::ZERO,Vec2::ZERO),
            ship("Cruiser",0,Vec2::new(-0.02*AU,0.0),Vec2::ZERO,Vec2::ZERO),
            ship("Frigate",0,Vec2::new(-0.03*AU,0.0),Vec2::ZERO,Vec2::ZERO),
            ship("Raider",1,Vec2::new(2.0*AU,0.0),Vec2::ZERO,Vec2::ZERO),
        ],0.0,7);
        w.bodies[0].ship_class=Some(ShipClass::Battleship);
        w.bodies[1].ship_class=Some(ShipClass::Cruiser);
        w.bodies[2].ship_class=Some(ShipClass::Frigate);
        w.set_station(BodyId(1),BodyId(0),Vec2::new(-0.05*AU,0.02*AU)).unwrap();
        w.set_station(BodyId(2),BodyId(0),Vec2::new(-0.09*AU,-0.02*AU)).unwrap();
        ingest_ahead(&mut w,BodyId(3),2.0*AU);
        // The picture is snapshotted every sensor frame and still has to cross to the wing.
        w.advance_to(38.0);
        let admiral=w.state(BodyId(0),w.time()).unwrap();
        let cruiser=w.screen_station(BodyId(1),BodyId(0),Vec2::new(-0.05*AU,0.0),admiral);
        let frigate=w.screen_station(BodyId(2),BodyId(0),Vec2::new(-0.09*AU,0.0),admiral);
        assert!(cruiser.x>0.15*AU && cruiser.x<0.5*AU,"cruiser station {}",cruiser.x/AU);
        assert!(frigate.x>0.4*AU && frigate.x<1.0*AU,"frigate station {}",frigate.x/AU);
        assert!(cruiser.x<frigate.x,"the heavier hull stays nearer the admiral");
        assert!(cruiser.x<2.0*AU && frigate.x<2.0*AU,"the screen stops short of the enemy");
        let Order::Follow {offset:live,..}=w.bodies[1].autopilot.unwrap().order else {panic!("station")};
        let angle=live.y.atan2(live.x).to_degrees();
        assert!(angle>100.0 && angle<156.0,"the wing walks off the aft station instead of jumping: {angle}");
        assert!(live.length()<0.2*AU,"depth eases, it does not lunge: {}",live.length()/AU);

        let mut close=World::new(System {bodies:vec![]},vec![
            ship("Admiral",0,Vec2::ZERO,Vec2::ZERO,Vec2::ZERO),
            ship("Cruiser",0,Vec2::new(-0.02*AU,0.0),Vec2::ZERO,Vec2::ZERO),
            ship("Frigate",0,Vec2::new(-0.03*AU,0.0),Vec2::ZERO,Vec2::ZERO),
            ship("Raider",1,Vec2::new(0.1*AU,0.0),Vec2::ZERO,Vec2::ZERO),
        ],0.0,7);
        close.bodies[1].ship_class=Some(ShipClass::Cruiser);
        close.bodies[2].ship_class=Some(ShipClass::Frigate);
        close.set_station(BodyId(1),BodyId(0),Vec2::new(-0.05*AU,0.0)).unwrap();
        close.set_station(BodyId(2),BodyId(0),Vec2::new(-0.09*AU,0.0)).unwrap();
        ingest_ahead(&mut close,BodyId(3),0.1*AU);
        close.advance_to(38.0);
        let admiral=close.state(BodyId(0),close.time()).unwrap();
        let cruiser=close.screen_station(BodyId(1),BodyId(0),Vec2::new(-0.05*AU,0.0),admiral);
        let frigate=close.screen_station(BodyId(2),BodyId(0),Vec2::new(-0.09*AU,0.0),admiral);
        assert!(cruiser.x>0.0 && frigate.x>cruiser.x,"blocking line {} {}",cruiser.x/AU,frigate.x/AU);
        assert!(frigate.x<0.1*AU,"the wing does not pass the enemy");

        let mut course=World::new(System {bodies:vec![]},vec![
            ship("Admiral",0,Vec2::ZERO,Vec2::new(0.0,30.0),Vec2::ZERO),
            ship("Cruiser",0,Vec2::ZERO,Vec2::ZERO,Vec2::ZERO),
        ],0.0,7);
        course.bodies[1].ship_class=Some(ShipClass::Cruiser);
        course.set_station(BodyId(1),BodyId(0),Vec2::new(0.0,-0.05*AU)).unwrap();
        let admiral=course.state(BodyId(0),course.time()).unwrap();
        let ahead=course.screen_station(BodyId(1),BodyId(0),Vec2::new(0.0,-0.05*AU),admiral);
        assert!(ahead.y>0.02*AU,"a station astern of the course is refused: {}",ahead.y/AU);
        let Order::Follow {offset:opening,..}=course.bodies[1].autopilot.unwrap().order else {panic!("station")};
        assert!(opening.y<0.0,"the new station is not taken in one step");
        course.advance_to(8.0*60.0);
        let Order::Follow {offset:later,..}=course.bodies[1].autopilot.unwrap().order else {panic!("station")};
        assert!(later.y>0.02*AU,"the wing should have wheeled ahead of the course: {}",later.y/AU);
        // Alongside the admiral stays close. It flips only when it would sit astern.
        course.set_station(BodyId(1),BodyId(0),Vec2::new(LIGHT_SECOND,0.0)).unwrap();
        let beside=course.screen_station(BodyId(1),BodyId(0),Vec2::new(LIGHT_SECOND,0.0),admiral);
        assert!(beside.y.abs()<1e-6 && (beside.x-LIGHT_SECOND).abs()<1e-6,"alongside was pushed out: {beside:?}");
        let behind=course.screen_station(BodyId(1),BodyId(0),Vec2::new(0.0,-LIGHT_SECOND),admiral);
        assert!((behind.y-LIGHT_SECOND).abs()<1e-6 && behind.x.abs()<1e-6,"astern alongside was not flipped: {behind:?}");
    }

    #[test]
    fn the_wing_eases_onto_a_new_bearing() {
        let ahead=Vec2::new(0.08*AU,0.0);
        let bearing=Vec2::new(0.0,0.08*AU);
        assert!((ease_screen_offset(ahead,bearing,0.0)-ahead).length()<1.0);
        let minute=ease_screen_offset(ahead,bearing,60.0);
        let turned=minute.y.atan2(minute.x).to_degrees();
        assert!((turned-30.0).abs()<1.0,"one minute should wheel thirty degrees, got {turned}");
        assert!((minute.length()-ahead.length()).abs()<1.0,"depth holds while only the bearing is known");
        let settled=ease_screen_offset(ahead,bearing,180.0);
        assert!(settled.y>settled.x.abs(),"three minutes finishes a right-angle wheel");

        let mut w=World::new(System {bodies:vec![]},vec![
            ship("Admiral",0,Vec2::ZERO,Vec2::ZERO,Vec2::ZERO),
            ship("Cruiser",0,Vec2::ZERO,Vec2::ZERO,Vec2::ZERO),
        ],0.0,11);
        w.bodies[1].ship_class=Some(ShipClass::Cruiser);
        w.set_station(BodyId(1),BodyId(0),ahead).unwrap();
        let f=FactionId(0);
        // A bearing with no range and no body behind it.
        let contact=w.contact_id(f,BodyId(0));
        w.perceptions.get_mut(&f).unwrap().ingest(Observation {
            detection:sensors::DetectionLevel::Bearing,contact,sensor:BodyId(0),origin:Vec2::ZERO,
            emitted_at:0.0,sensor_received_at:0.0,decider_received_at:0.0,
            measurement:Measurement::Bearing {bearing:std::f64::consts::FRAC_PI_2,sigma:0.01},
            snr:1e9,source:Source::Emission,
        },&w.system);
        // Drop the accidental self-association so the bearing stays an unresolved contact.
        w.association.clear();
        w.reverse_association.clear();
        w.advance_to(25.);
        repeat_fix(&mut w, contact);
        w.advance_to(40.0);
        let Order::Follow {offset:live,..}=w.bodies[1].autopilot.unwrap().order else {panic!("station")};
        let angle=live.y.atan2(live.x).to_degrees();
        assert!(angle>3.0 && angle<45.0,"bearing should start the wheel, not finish it: {angle}");
        assert!(live.x>live.y,"still mostly on the opening axis");
        let admiral=w.state(BodyId(0),w.time()).unwrap();
        let ideal=w.screen_station(BodyId(1),BodyId(0),live,admiral);
        assert!(ideal.y>ideal.x && ideal.y>0.05*AU,"the dressed station lies along the bearing");
    }

    #[test]
    fn intercept_order_joins_a_friendly_ship() {
        let base = Vec2::new(2.0 * AU, 0.0);
        let specs = vec![
            ship("Chaser", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("Runner", 0, base + Vec2::new(5.0 * LIGHT_SECOND, 0.0), Vec2::new(0.0, 30.0), Vec2::new(0.0, 1.0 * G0)),
        ];
        let mut w = World::new(sun(), specs, 0.0, 1);
        w.set_intercept(BodyId(0), InterceptTarget::Own(BodyId(1))).unwrap();
        w.advance_to(6.0 * 3600.0);
        let t = w.time();
        let (a, b) = (w.bodies[0].trajectory.state_at(t).unwrap(), w.bodies[1].trajectory.state_at(t).unwrap());
        assert!((a.pos - b.pos).length() < 2.0 * autopilot::STANDOFF_KM, "{}", (a.pos - b.pos).length());
        assert!(w.bodies[0].trajectory.thrust_at(t).unwrap().length() < 1.5 * G0, "throttled to match");
    }

    #[test]
    fn move_order_finishes_at_a_point_and_keeps_the_drive_off() {
        let sys = crate::scenario::home_system();
        let p = sys.state(1, 0.0);
        let s = ship("Mover", 0, p.pos + Vec2::new(60_000.0, 0.0), p.vel + Vec2::new(4.0, 0.0), Vec2::ZERO);
        let mut w = World::new(sys, vec![s], 0.0, 1);
        let target = p.pos + Vec2::new(-200_000.0, 150_000.0);
        w.set_move(BodyId(0), target).unwrap();
        assert!(matches!(w.bodies[0].autopilot.unwrap().order, Order::MoveTo { frame: 1, .. }));
        while w.time() < 3.0 * 3600.0 && w.bodies[0].autopilot.unwrap().status != AutopilotStatus::Holding {
            w.advance_to(w.time()+1.0);
        }
        let t = w.time();
        let pl = w.system.state(1, t);
        let st = w.bodies[0].trajectory.state_at(t).unwrap();
        let want = pl.pos + Vec2::new(-200_000.0, 150_000.0);
        assert!((st.pos - want).length() < 20.0, "off by {} km", (st.pos - want).length());
        assert!((st.vel - pl.vel).length() < 0.2, "at rest in the planet frame");
        assert_eq!(w.bodies[0].autopilot.unwrap().status, AutopilotStatus::Holding);
        for _ in 0..60 {
            w.advance_to(w.time()+60.0);
            assert_eq!(w.bodies[0].trajectory.last().thrust, Vec2::ZERO);
            assert_eq!(w.bodies[0].commanded, Vec2::ZERO);
            assert_eq!(w.bodies[0].autopilot.unwrap().status, AutopilotStatus::Holding);
        }
        // Gravity can move the ship after completion, but cannot restart its order.
        assert!((w.state(BodyId(0),w.time()).unwrap().pos-target).length()>10.0);
        w.set_move(BodyId(0),target+Vec2::new(10_000.0,0.0)).unwrap();
        w.advance_to(w.time()+2.0);
        assert!(w.bodies[0].trajectory.last().thrust.length()>0.0,"new orders resume the drive");
        assert!(w.losses.is_empty());
    }

    #[test]
    fn move_order_goes_around_the_planet_not_through_it() {
        let sys = crate::scenario::home_system();
        let p = sys.state(1, 0.0);
        let s = ship("Mover", 0, p.pos + Vec2::new(80_000.0, 0.0), p.vel, Vec2::ZERO);
        let mut w = World::new(sys, vec![s], 0.0, 1);
        w.set_move(BodyId(0), p.pos + Vec2::new(-80_000.0, 0.0)).unwrap();
        while w.time() < 3.0 * 3600.0 && w.bodies[0].autopilot.unwrap().status != AutopilotStatus::Holding {
            w.advance_to(w.time()+1.0);
        }
        assert_eq!(w.bodies[0].autopilot.unwrap().status, AutopilotStatus::Holding);
        assert!(w.losses.is_empty(), "{:?}", w.losses);
        let t = w.time();
        let st = w.bodies[0].trajectory.state_at(t).unwrap();
        let want = w.system.state(1, t).pos + Vec2::new(-80_000.0, 0.0);
        assert!((st.pos - want).length() < 50.0, "off by {} km", (st.pos - want).length());
    }

    #[test]
    fn cannot_move_into_a_planet() {
        let sys = crate::scenario::home_system();
        let p = sys.state(1, 0.0);
        let s = ship("Mover", 0, p.pos + Vec2::new(80_000.0, 0.0), p.vel, Vec2::ZERO);
        let mut w = World::new(sys, vec![s], 0.0, 1);
        assert_eq!(w.set_move(BodyId(0), p.pos), Err(OrderError::InvalidTarget));
    }

    #[test]
    fn reaching_the_region_wins_and_losing_the_ship_loses() {
        let base = Vec2::new(2.0 * AU, 0.0);
        let make = |thrust: Vec2| {
            let specs = vec![
                ship("Runner", 0, base, Vec2::ZERO, thrust),
                ship("Hunter", 1, base + Vec2::new(0.0, 0.05 * AU), Vec2::ZERO, Vec2::ZERO),
            ];
            let mut w = World::new(sun(), specs, 0.0, 1);
            w.objective = Some(Objective {
                sensor_site:None,
                name: "gate".into(),
                center: base + Vec2::new(1e6, 0.0),
                radius: 1e5,
                protect: BodyId(0),
                player:None,
                defeat: None,
                prize: None,
                wipe: false,
                defender: FactionId(0),
                attacker: FactionId(1),
                stance: Stance::Intercept,
                withdrawal_continues:false,extract:false,escape_at_center:false,disengage_wins:false,prize_taken:false,escape_by:None,
            });
            w
        };
        let mut w = make(Vec2::new(G0, 0.0));
        let mut kinds = vec![];
        while let Some(a) = w.advance_until_alert(86_400.0, Some(FactionId(1))) {
            kinds.push(a.kind.clone());
            if a.kind == AlertKind::GameOver {
                break;
            }
        }
        assert!(matches!(kinds[0], AlertKind::NewContact(_)), "the hunter sees the runner's drive first");
        assert_eq!(kinds.last(), Some(&AlertKind::GameOver), "everyone hears the result");
        assert_eq!(w.outcome.as_ref().unwrap().winner, FactionId(0));
        assert!(w.time() < 86_400.0, "stopped at the alert");

        let mut w = make(Vec2::ZERO);
        w.destroy(BodyId(0), 0.0, LossCause::Impact(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner, FactionId(1));

        let mut w = make(Vec2::ZERO);
        w.objective.as_mut().unwrap().defeat=Some(BodyId(1));
        w.destroy(BodyId(1), 0.0, LossCause::Impact(0));
        let outcome=w.outcome.clone().expect("raider destruction ends the scenario");
        assert_eq!(outcome.winner,FactionId(0));
        assert_eq!(outcome.reason,"Hunter was destroyed");
        assert!(w.alerts.iter().any(|a|a.kind==AlertKind::GameOver));
        w.destroy(BodyId(0),0.0,LossCause::Impact(0));
        assert_eq!(w.outcome,Some(outcome),"later losses cannot overwrite the result");
    }

    #[test]
    fn prize_wipe_and_player_faction_award_the_other_side() {
        let make=|prize:Option<BodyId>,wipe:bool,attacker:FactionId,defender:FactionId| {
            let specs=vec![
                ship("Player",0,Vec2::new(AU,0.0),Vec2::ZERO,Vec2::ZERO),
                ship("Ally",0,Vec2::new(AU,1e5),Vec2::ZERO,Vec2::ZERO),
                ship("Enemy",1,Vec2::new(-AU,0.0),Vec2::ZERO,Vec2::ZERO),
                ship("Wing",1,Vec2::new(-AU,1e5),Vec2::ZERO,Vec2::ZERO),
            ];
            let mut w=World::new(sun(),specs,0.0,1);
            w.objective=Some(Objective {sensor_site:None,name:"fleet".into(),center:Vec2::ZERO,radius:1.0,
                protect:BodyId(0),player:Some(BodyId(0)),defeat:None,prize,wipe,defender,attacker,stance:Stance::Intercept,
                withdrawal_continues:false,extract:false,escape_at_center:false,disengage_wins:false,prize_taken:false,escape_by:None});
            w
        };
        let mut w=make(Some(BodyId(3)),false,FactionId(0),FactionId(1));
        w.destroy(BodyId(2),0.0,LossCause::Impact(0));
        assert!(w.outcome.is_none(),"a screening ship is not the prize");
        w.destroy(BodyId(3),0.0,LossCause::Impact(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner,FactionId(0));

        let mut w=make(Some(BodyId(3)),false,FactionId(0),FactionId(1));
        w.destroy(BodyId(0),0.0,LossCause::Impact(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner,FactionId(1),"the attacker's death awards the defender");
        assert!(w.bodies[1].alive_at(0.0));

        let mut w=make(None,false,FactionId(1),FactionId(0));
        w.destroy(BodyId(0),0.0,LossCause::Impact(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner,FactionId(1),"the defender's death still awards the attacker");

        let mut w=make(None,true,FactionId(0),FactionId(1));
        w.destroy(BodyId(2),0.0,LossCause::Impact(0));
        assert!(w.outcome.is_none());
        w.destroy(BodyId(1),0.0,LossCause::Impact(0));
        assert!(w.outcome.is_none(),"the flagship still fights");
        w.destroy(BodyId(3),0.0,LossCause::Impact(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner,FactionId(0));
    }

    #[test]
    fn scored_exits_follow_the_objective_flags() {
        use crate::scenario::{self, Scenario};
        let home=scenario::home_system();
        let mut escort=Scenario::Escort.build(42,home.clone());
        escort.destroy(BodyId(2),0.0,LossCause::Withdrawn);
        assert!(escort.outcome.is_none(),"the raider escaping is not a clean escort win");
        assert!(escort.objective.as_ref().unwrap().defeat.is_none());
        let mut escort=Scenario::Escort.build(42,home.clone());
        escort.destroy(BodyId(2),0.0,LossCause::Impact(0));
        assert_eq!(escort.outcome.as_ref().unwrap().winner,FactionId(0));
        assert!(escort.outcome.as_ref().unwrap().reason.contains("destroyed"));

        let mut raid=Scenario::Raid.build(42,home.clone());
        raid.destroy(BodyId(1),0.0,LossCause::Impact(0));
        assert!(raid.outcome.is_none() && raid.objective.as_ref().unwrap().prize_taken);
        raid.destroy(BodyId(0),0.0,LossCause::Impact(0));
        assert_eq!(raid.outcome.as_ref().unwrap().winner,FactionId(1),"dying before extraction loses the raid");

        let mut raid=Scenario::Raid.build(42,home.clone());
        raid.destroy(BodyId(1),0.0,LossCause::Impact(0));
        raid.destroy(BodyId(0),0.0,LossCause::Withdrawn);
        assert_eq!(raid.outcome.as_ref().unwrap().winner,FactionId(0));
        assert!(raid.outcome.as_ref().unwrap().reason.contains("withdrew"));

        let mut hide=Scenario::HideAndSeek.build(42,home.clone());
        hide.destroy(BodyId(1),0.0,LossCause::Impact(0));
        assert_eq!(hide.outcome.as_ref().unwrap().winner,FactionId(0));
        assert!(hide.outcome.as_ref().unwrap().reason.contains("destroyed"));
        let mut hide=Scenario::HideAndSeek.build(42,home.clone());
        hide.destroy(BodyId(1),0.0,LossCause::Withdrawn);
        assert_eq!(hide.outcome.as_ref().unwrap().winner,FactionId(1));
        assert!(hide.outcome.as_ref().unwrap().reason.contains("withdrew"));
        let mut hide=Scenario::HideAndSeek.build(42,home.clone());
        hide.destroy(BodyId(1),0.0,LossCause::Surrendered);
        assert_eq!(hide.outcome.as_ref().unwrap().winner,FactionId(0),"giving up is not reaching the ground");
        assert!(hide.outcome.as_ref().unwrap().reason.contains("surrendered"));
        let mut hide=Scenario::HideAndSeek.build(42,home.clone());
        hide.destroy(BodyId(0),0.0,LossCause::Withdrawn);
        assert_eq!(hide.outcome.as_ref().unwrap().winner,FactionId(1),"the hunter disengaging scores for the quarry");

        let mut last=Scenario::LastShip.build(42,home.clone());
        last.destroy(BodyId(0),0.0,LossCause::Withdrawn);
        assert_eq!(last.outcome.as_ref().unwrap().winner,FactionId(0));
        let mut last=Scenario::LastShip.build(42,home.clone());
        last.destroy(BodyId(0),0.0,LossCause::Surrendered);
        assert_eq!(last.outcome.as_ref().unwrap().winner,FactionId(1),"giving up is not the withdrawal");
        let mut last=Scenario::LastShip.build(42,home.clone());
        last.destroy(BodyId(1),0.0,LossCause::Impact(0));
        assert_eq!(last.outcome.as_ref().unwrap().winner,FactionId(0));
        let mut last=Scenario::LastShip.build(42,home.clone());
        last.destroy(BodyId(0),0.0,LossCause::Impact(0));
        assert_eq!(last.outcome.as_ref().unwrap().winner,FactionId(1));
    }

    #[test]
    fn escort_and_convoy_continue_while_the_transport_lives() {
        use crate::scenario::{self,Scenario};
        let home=scenario::home_system();
        let mut escort=Scenario::Escort.build(42,home.clone());
        let objective=escort.objective.clone().unwrap();
        let player=objective.player.unwrap();
        assert_ne!(player,objective.protect);
        assert!(escort.body(objective.protect).unwrap().alive_at(0.0));
        escort.destroy(player,0.0,LossCause::Impact(0));
        assert!(escort.outcome.is_none(),"the escort continues while the transport lives");
        escort.destroy(objective.protect,0.0,LossCause::Impact(0));
        assert_eq!(escort.outcome.as_ref().unwrap().winner,objective.attacker,"losing the transport loses the escort");

        let mut escort=Scenario::Escort.build(42,home.clone());
        let player=escort.objective.as_ref().unwrap().player.unwrap();
        escort.destroy(player,0.0,LossCause::Surrendered);
        assert!(escort.outcome.is_none(),"surrender of the flagship leaves the transport's escort running");

        let mut convoy=Scenario::Convoy.build(42,home.clone());
        let objective=convoy.objective.clone().unwrap();
        convoy.destroy(objective.player.unwrap(),0.0,LossCause::Impact(0));
        assert!(convoy.outcome.is_none(),"the convoy continues while the transport lives");
        convoy.destroy(objective.protect,0.0,LossCause::Impact(0));
        assert_eq!(convoy.outcome.as_ref().unwrap().winner,objective.attacker);

        let mut armada=Scenario::Armada.build(42,home);
        let objective=armada.objective.clone().unwrap();
        assert_eq!(objective.player,Some(objective.protect));
        armada.destroy(objective.player.unwrap(),0.0,LossCause::Impact(0));
        assert!(armada.outcome.is_some(),"a flagship that is also the protected ship still ends the fight");
    }

    #[test]
    fn a_new_contact_stops_the_clock_for_its_faction_only() {
        let base = Vec2::new(2.0 * AU, 0.0);
        let specs = vec![
            ship("Watcher", 0, base, Vec2::ZERO, Vec2::ZERO),
            // A cold ship that lights its drive at T+600; its light arrives ~30 s later.
            ship("Sleeper", 1, base + Vec2::new(30.0 * LIGHT_SECOND, 0.0), Vec2::ZERO, Vec2::ZERO),
        ];
        let mut w = World::new(sun(), specs, 3600.0, 1);
        for b in &mut w.bodies {b.controls.screens=controls::Mode::Off;}
        w.bodies[0].sensors.passive=false; // Isolate DF: cold is silent, drive ignition is visible.
        assert!(w.advance_until_alert(600.0, Some(FactionId(0))).is_none());
        w.set_thrust(BodyId(1),Vec2::new(0.0,20.0*G0)).unwrap();
        let a = w.advance_until_alert(3600.0, Some(FactionId(0))).expect("noticed");
        assert!(matches!(a.kind, AlertKind::NewContact(_)));
        assert!(a.t >= 630.0 && a.t <= 650.0, "when the light arrived: {}", a.t);
    }

    /// Two shooters 3 ls apart and a target 4 ls away burning at `accel_g` across their
    /// line of sight, so it is tracked. Returns the world at T+60 and the contact.
    fn range(accel_g: f64) -> (World, ContactId) {
        let base = Vec2::new(2.0 * AU, 0.0);
        let specs = vec![
            ship("Shooter", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("Spotter", 0, base + Vec2::new(0.0, 3.0 * LIGHT_SECOND), Vec2::ZERO, Vec2::ZERO),
            ship("Target", 1, base + Vec2::new(4.0 * LIGHT_SECOND, 1.5 * LIGHT_SECOND), Vec2::new(0.0, 5.0), Vec2::new(0.0, accel_g * G0)),
        ];
        let mut w = World::new(sun(), specs, 3600.0, 11);
        for b in &mut w.bodies {b.controls.ecm=controls::Mode::Off;b.controls.screens=controls::Mode::Off;}
        w.ping(BodyId(0));
        w.advance_to(60.0);
        let c = *w.contact_truth(FactionId(0)).keys().next().expect("target tracked");
        (w, c)
    }

    fn delta_v_used(w: &World, id: BodyId) -> f64 {
        let traj = &w.bodies[id.0 as usize].trajectory;
        let segs = traj.segments();
        let end = traj.end().unwrap_or(w.time());
        segs.iter()
            .enumerate()
            .map(|(k, s)| {
                let t1 = segs.get(k + 1).map_or(end, |n| n.t0).min(end);
                s.thrust.length() * (t1 - s.t0).max(0.0)
            })
            .sum()
    }

    /// Controlled, accurate fire-control solution for testing physical beam delivery.
    fn know_track_velocity(w:&mut World,c:ContactId) {
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.p[2][2]=1e-4;
        tr.p[3][3]=1e-4;
    }

    pub(super) fn beam_trial() -> (World, ContactId) {
        let base = Vec2::new(20.0 * AU, 0.0);
        let mut w = World::new(sun(), vec![
            ship("Emitter", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("Target", 1, base + Vec2::new(LIGHT_SECOND, 0.0), Vec2::ZERO, Vec2::ZERO),
        ], 10.0, 13);
        // Isolate weapon physics from the separately tested automation policy.
        for b in &mut w.bodies {b.controls.ecm=controls::Mode::Off;b.controls.screens=controls::Mode::Off;}
        let c = w.contact_id(FactionId(0), BodyId(1));
        w.perceptions.get_mut(&FactionId(0)).unwrap().ingest(Observation {detection:crate::sensors::DetectionLevel::Resolved,
            contact: c, sensor: BodyId(0), origin: base, emitted_at: 0.0,
            sensor_received_at: 0.0, decider_received_at: 0.0,
            measurement: Measurement::BearingRange { bearing: 0.0, range: LIGHT_SECOND, sigma_bearing: 1e-10, sigma_range: 1e-5 },
            snr: 1e9, source: Source::Echo,
        }, &w.system);
        (w, c)
    }

    #[test]
    fn cold_coasting_ships_get_half_ef_only_in_full_stellar_shade() {
        use crate::celestial::{Celestial,CelestialKind,Orbit};
        for kind in [CelestialKind::Planet,CelestialKind::Moon] {
            let system=System {bodies:vec![
                Celestial {name:"Star".into(),kind:CelestialKind::Star,gm:0.0,radius:100.0,orbit:Orbit::Fixed(Vec2::ZERO)},
                Celestial {name:"Shade".into(),kind,gm:0.0,radius:10.0,orbit:Orbit::Fixed(Vec2::new(1000.0,0.0))},
            ]};
            let mut w=World::new(system,vec![ship("Cold",0,Vec2::new(1020.0,0.0),Vec2::ZERO,Vec2::ZERO)],0.0,42);
            let normal=w.bodies[0].emissivity_factors(0.0).value();
            assert_eq!(w.system.stellar_visibility(Vec2::new(1020.0,0.0),0.0,None),0.0);
            assert_eq!(w.historical_signature(BodyId(0),0.0).unwrap().value(),normal*0.5);
            // A smaller apparent occulter produces partial light, not a full bonus.
            assert!(w.system.stellar_visibility(Vec2::new(1200.0,0.0),0.0,None)>0.0);
            let b=&mut w.bodies[0];
            b.thermal.heat_j=0.3*SHIP_HEAT_LIMIT_J*b.thermal.capacity_scale;
            assert_eq!(b.emissivity_in_system(0.0,&w.system).value(),b.emissivity_factors(0.0).value());
            b.thermal.heat_j=0.0;b.trajectory.set_thrust(0.0,Vec2::new(G0,0.0)).unwrap();
            assert_eq!(b.emissivity_in_system(0.0,&w.system).value(),b.emissivity_factors(0.0).value());
            b.trajectory=crate::kinematics::Trajectory::new(0.0,State {pos:Vec2::new(980.0,0.0),vel:Vec2::ZERO});
            assert_eq!(b.emissivity_in_system(0.0,&w.system).value(),normal);
        }
    }

    #[test]
    fn standoff_adapts_to_last_lrm_without_replacing_the_order() {
        let (mut w,c)=beam_trial();let id=BodyId(0);
        w.bodies[0].trajectory=crate::kinematics::Trajectory::new(0.0,State {pos:Vec2::new(20.0*AU-20.0*LIGHT_SECOND,0.0),vel:Vec2::ZERO});
        w.bodies[0].magazine[Payload::Nuclear.index()]=1;
        w.set_combat_range(id,InterceptTarget::Contact(c),true).unwrap();
        assert!(w.bodies[0].trajectory.last().thrust.x<0.0,"retreat beyond SRMs with LRMs");
        w.bodies[0].magazine[Payload::Nuclear.index()]=0;w.guide(id);
        assert!(w.bodies[0].trajectory.last().thrust.x>0.0,"approach to outside beams after LRMs");
        assert!(matches!(w.bodies[0].autopilot.unwrap().order,Order::CombatRange(_,true)));
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.remove(&c);w.guide(id);
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
    }

    #[test]
    fn every_target_mode_coasts_on_stale_light_and_resumes_only_on_a_fresh_report() {
        for mode in 0..5 {
            let (mut world,contact)=beam_trial();
            let pilot=BodyId(0);
            // Do not start exactly on the one-light-second Alongside station.
            world.bodies[0].trajectory=Trajectory::new(0., State {
                pos:Vec2::new(20.*AU,4.*LIGHT_SECOND),vel:Vec2::ZERO,
            });
            let target=InterceptTarget::Contact(contact);
            let side=FactionId(0);
            let mut report=world.perception(side).unwrap().contacts[&contact].last;
            match mode {
                0=>world.set_intercept(pilot,target),
                1=>world.set_flyby(pilot,target),
                2=>world.set_alongside(pilot,target),
                _=>world.set_combat_range(pilot,target,mode==3),
            }.unwrap();
            let order=world.bodies[0].autopilot.unwrap().order;
            assert!(world.bodies[0].trajectory.last().thrust.length()>0., "{order:?}");
            world.time=TRACK_STALE_S.value+1.;
            world.guide(pilot);
            assert_eq!(world.bodies[0].autopilot.unwrap().status,AutopilotStatus::NoTrack,"{order:?}");
            assert_eq!(world.bodies[0].trajectory.last().thrust,Vec2::ZERO,"{order:?}");
            report.sensor_received_at=world.time;
            report.decider_received_at=world.time;
            report.emitted_at=world.time-1.;
            world.perceptions.get_mut(&side).unwrap().ingest(report,&world.system);
            world.guide(pilot);
            assert_eq!(world.bodies[0].autopilot.unwrap().order,order);
            assert_ne!(world.bodies[0].autopilot.unwrap().status,AutopilotStatus::NoTrack,"{order:?}");
            assert!(world.bodies[0].trajectory.last().thrust.length()>0.,"{order:?}");
        }
    }

    #[test]
    fn enemy_alongside_uses_sensor_estimate_and_coasts_without_track() {
        let (mut w,c)=beam_trial();
        let pos=w.state(BodyId(0),w.time).unwrap().pos+Vec2::new(0.0,LIGHT_SECOND);
        w.bodies[0].trajectory=crate::kinematics::Trajectory::new(w.time,State {pos,vel:Vec2::ZERO});
        w.set_alongside(BodyId(0),InterceptTarget::Contact(c)).unwrap();
        let Order::Alongside {target,offset}=w.bodies[0].autopilot.unwrap().order else {panic!("alongside");};
        assert_eq!(target,c);assert!((offset.length()-LIGHT_SECOND).abs()<1e-6);
        let thrust=w.bodies[0].trajectory.last().thrust;
        assert!(thrust.length()>0.0);
        // Change hidden truth without changing the received track: helm must not notice.
        w.bodies[1].trajectory=crate::kinematics::Trajectory::new(0.0,State {pos:Vec2::new(100.0*AU,0.0),vel:Vec2::ZERO});
        w.guide(BodyId(0));
        assert!((w.bodies[0].trajectory.last().thrust-thrust).length()<1e-9);
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.remove(&c);
        w.guide(BodyId(0));
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::NoTrack);
        assert_eq!(w.set_alongside(BodyId(0),InterceptTarget::Contact(ContactId(999))),Err(OrderError::NoTrack));
    }

    #[test]
    fn thermal_limit_applies_to_manual_orders_and_dump_recovers_thrust() {
        let (mut w,_)=beam_trial();
        let id=BodyId(0);let full=w.bodies[0].max_accel();
        let cold=w.bodies[0].emissivity_factors(0.0).value();
        w.bodies[0].screen_up=true;w.bodies[0].thermal.field=1.0;
        assert_eq!(w.bodies[0].emissivity_factors(0.0).value(),cold,"screens do not inflate EF");
        w.bodies[0].thermal.add_waste_heat(SHIP_HEAT_LIMIT_J*0.75);
        w.set_thrust(id,Vec2::new(full,0.0)).unwrap();
        assert!((w.bodies[0].trajectory.last().thrust.length()-full*0.5).abs()<1e-6,"75% heat is half thrust");
        w.bodies[0].thermal.heat_j=SHIP_HEAT_LIMIT_J;
        w.set_thrust(id,Vec2::new(full,0.0)).unwrap();
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO,"a full tank cannot sprint");
        w.bodies[0].thermal.heat_j=SHIP_HEAT_LIMIT_J*0.75;
        w.set_thrust(id,Vec2::new(full,0.0)).unwrap();
        let hot=w.bodies[0].emissivity_factors(0.0).value();
        w.set_heat_dump(id,true).unwrap();
        assert!(w.bodies[0].emissivity_factors(0.0).value()>hot*2.0);
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        assert!(!w.bodies[0].thermal.can_fire());
        assert!(w.historical_ef(id,0.0)>hot*2.0);
        w.time=600.0;w.guide(id);
        assert_eq!(w.bodies[0].thermal.thrust_factor(),1.0);
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        w.set_heat_dump(id,false).unwrap();assert!(!w.bodies[0].thermal.dumping);
        assert!((w.bodies[0].trajectory.last().thrust.length()-full).abs()<1e-8);
        assert!(w.bodies[0].thermal.can_fire());
    }

    #[test]
    fn depleted_shields_pass_excess_damage_without_destroying_the_generator() {
        let (mut w,_)=beam_trial();let b=&mut w.bodies[1];
        b.controls.screens=controls::Mode::On;b.screen_up=true;b.thermal.field=0.5;
        b.damage.hull=1e6;b.damage.hull_max=1e6;
        w.deliver(BodyId(1),0.0,SCREEN_CAPACITY_J.value,Payload::Beam,BodyId(0));
        let b=&w.bodies[1];assert_eq!(b.thermal.field,0.0);
        let credited=SCREEN_CAPACITY_J.value*0.5*screen_heat_multiplier();
        assert!((b.thermal.captured_j-credited).abs()<credited*1e-9+1.0);
        assert!((b.thermal.heat_j-credited).abs()<credited*1e-9+1.0);
        assert!(w.hits[0].energy_j>w.hits[0].screened_j);
        assert!(b.thermal.balance_error().abs()<1.0);
        w.advance_to(60.0);assert!(w.bodies[1].thermal.field>0.0019);
    }

    #[test]
    fn automatic_main_beam_leaves_missiles_to_dedicated_defences() {
        let (mut w,c)=beam_trial();
        w.bodies[1].kind=BodyKind::Missile;
        w.arm_beams(BodyId(0)).unwrap();
        assert_eq!(w.bodies[0].beam_target,None);
        assert_eq!(w.bodies[0].beam_emitted_j,0.0);
        w.engage_beam(BodyId(0),Some(c)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j,SHIP_BEAM_ENERGY_J.value,"explicit manual orders still work");
    }

    #[test]
    fn armed_beams_acquire_without_target_orders_and_obey_hold_fire() {
        let (mut w, c) = beam_trial();
        // The first fix does not know velocity, so the pulse is predicted to miss by thousands of kilometres.
        assert!(!w.beam_worth_firing(BodyId(0),c));
        w.arm_beams(BodyId(0)).unwrap();
        assert!(w.bodies[0].beam_auto);
        assert_eq!(w.bodies[0].beam_target, None);
        assert_eq!(w.bodies[0].beam_emitted_j, 0.0);
        know_track_velocity(&mut w, c);
        w.control_beam(BodyId(0), w.bodies[0].beam_order);
        assert_eq!(w.bodies[0].beam_target, Some(c));
        assert_eq!(w.bodies[0].beam_emitted_j, SHIP_BEAM_ENERGY_J.value);
        w.advance_to(SHIP_BEAM_RECHARGE_S.value);
        assert_eq!(w.bodies[0].beam_emitted_j, 2.0 * SHIP_BEAM_ENERGY_J.value);
        w.engage_beam(BodyId(0), None).unwrap();
        w.advance_to(40.0);
        assert!(!w.bodies[0].beam_auto);
        assert_eq!(w.bodies[0].beam_emitted_j, 2.0 * SHIP_BEAM_ENERGY_J.value);

        let (mut w, c) = beam_trial();
        know_track_velocity(&mut w, c);
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap().x[0] += 10.0 * LIGHT_SECOND;
        w.arm_beams(BodyId(0)).unwrap();
        assert_eq!(w.bodies[0].beam_target, None);
        assert_eq!(w.bodies[0].beam_emitted_j, 0.0);
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap().x[0] -= 10.0 * LIGHT_SECOND;
        w.advance_to(1.0);
        assert_eq!(w.bodies[0].beam_target, Some(c));
        assert_eq!(w.bodies[0].beam_emitted_j, SHIP_BEAM_ENERGY_J.value);
        let scenario = crate::scenario::transport_intercept();
        assert!(scenario.bodies[1].beam_auto && scenario.bodies[2].beam_auto);
        assert!(!scenario.bodies[0].beam_auto && !scenario.bodies[3].beam_auto);
    }

    #[test]
    fn automatic_beams_wait_for_estimated_range_and_a_track() {
        let (mut w, c) = beam_trial();
        let p = w.perceptions.get_mut(&FactionId(0)).unwrap();
        p.contacts.get_mut(&c).unwrap().track.as_mut().unwrap().x[0] += 10.0 * LIGHT_SECOND;
        w.arm_beams(BodyId(0)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j, 0.0);
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap().x[0] -= 10.0 * LIGHT_SECOND;
        know_track_velocity(&mut w, c);
        w.control_beam(BodyId(0), w.bodies[0].beam_order);
        assert_eq!(w.bodies[0].beam_emitted_j, SHIP_BEAM_ENERGY_J.value);
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track = None;
        w.time = 10.0;
        w.control_beam(BodyId(0), w.bodies[0].beam_order);
        assert_eq!(w.bodies[0].beam_emitted_j, SHIP_BEAM_ENERGY_J.value);
    }

    #[test]
    fn long_range_beams_require_useful_coupling_and_a_credible_aim() {
        // Excellent tracking allows a modest extension beyond the nominal 6 LS.
        let (mut w,c)=beam_trial();
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.x[0]+=5.2*LIGHT_SECOND;tr.p=[[0.0;6];6];
        assert!(w.beam_worth_firing(BodyId(0),c));
        w.arm_beams(BodyId(0)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j,SHIP_BEAM_ENERGY_J.value);
        // Even perfect tracks do not make tiny coupled fractions worth firing.
        for class in [ShipClass::Frigate,ShipClass::Cruiser,ShipClass::Battleship] {
            let (mut w,c)=beam_trial();w.bodies[0].ship_class=Some(class);
            let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
            tr.x[0]+=29.0*LIGHT_SECOND;tr.p=[[0.0;6];6];
            assert!(!w.beam_worth_firing(BodyId(0),c));
            w.arm_beams(BodyId(0)).unwrap();
            assert!(!w.combat_events(None).iter().any(|e|e.kind==CombatKind::BeamPulse));
        }
        let (mut w,c)=beam_trial();
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.x[0]+=5.2*LIGHT_SECOND;tr.p=[[0.0;6];6];tr.p[1][1]=100.0;
        assert!(!w.beam_worth_firing(BodyId(0),c),"uncertain aim must hold fire even at moderately extended range");
        w.engage_beam(BodyId(0),Some(c)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j,SHIP_BEAM_ENERGY_J.value,"directed shots accept the player's risk");
    }

    #[test]
    fn a_null_close_solution_does_not_fire_or_spin_up_the_spinal() {
        let (mut w,c)=beam_trial();
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.x[0]+=LIGHT_SECOND;
        tr.p=[[0.0;6];6];
        tr.p[1][1]=10_000.0;
        assert!(!w.beam_worth_firing(BodyId(0),c),"a hundred-kilometre miss inside two light-seconds is not a shot");
        w.arm_beams(BodyId(0)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j,0.0);
        assert!(w.combat_events(None).iter().all(|e|e.kind!=CombatKind::SpinalPulse));

        let (mut w,c)=beam_trial();
        let b=&mut w.bodies[0];
        b.ship_class=Some(ShipClass::Battleship);
        b.thermal.capacity_scale=8.0;
        b.thermal.capacitor_multiplier=2.0;
        b.thermal.capacitor_j=b.thermal.capacitor_capacity();
        b.facing=0.0;
        b.turn_target=0.0;
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.p=[[0.0;6];6];
        tr.p[1][1]=10_000.0;
        assert!(!w.spinal_worth_firing(BodyId(0),c));
        w.arm_beams(BodyId(0)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j,0.0,"the spinal mount does not spend the tank on an empty solution");
        assert!(w.combat_events(None).iter().all(|e|e.kind!=CombatKind::SpinalPulse));

        let (mut w,c)=beam_trial();
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.x[0]+=LIGHT_SECOND;
        tr.p=[[0.0;6];6];
        assert!(w.beam_worth_firing(BodyId(0),c));
        w.arm_beams(BodyId(0)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j,SHIP_BEAM_ENERGY_J.value);
    }
    #[test]
    fn damaged_systems_change_capability_and_destroyed_weapons_stop() {
        use crate::damage::{System as S,Condition as D};
        let (mut w,c)=beam_trial();
        let max=w.bodies[0].max_accel();
        w.bodies[0].damage.systems[S::Propulsion as usize]=D::Damaged;
        assert_eq!(w.bodies[0].max_accel(),0.0);
        w.set_thrust(BodyId(0),Vec2::new(max,0.0)).unwrap();
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        w.bodies[0].damage.systems[S::Propulsion as usize]=D::Destroyed;
        w.set_thrust(BodyId(0),Vec2::new(max,0.0)).unwrap();
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        w.bodies[0].damage.systems[S::Beam as usize]=D::Damaged;
        w.fire_beam(BodyId(0),c).unwrap();
        assert_eq!(w.bodies[0].beam_ready_at,2.0*SHIP_BEAM_RECHARGE_S.value);
        w.bodies[0].damage.systems[S::Beam as usize]=D::Destroyed;
        assert_eq!(w.fire_beam(BodyId(0),c),Err(OrderError::PowerOrHeat));
        w.bodies[0].damage.systems[S::Launcher as usize]=D::Destroyed;
        assert_eq!(w.queue_launch(BodyId(0),c,Payload::Nuclear),Err(OrderError::PowerOrHeat));
        w.bodies[0].damage.systems[S::Active as usize]=D::Destroyed;
        assert!(!w.ping(BodyId(0)));
        w.bodies[0].damage.systems[S::Passive as usize]=D::Damaged;
        assert_eq!(w.bodies[0].sensor_effectiveness(),[0.5,1.0]);
    }
    #[test]
    fn hull_damage_limits_thrust_at_inclusive_thresholds_and_stacks_with_system_damage() {
        use crate::damage::{System as S,Condition as D};
        let (mut w,_)=beam_trial();
        let base=w.bodies[0].max_accel();
        w.bodies[0].damage.hull_max=1000.0;
        for (hull,factor) in [(1000.0,1.0),(501.0,1.0),(500.0,0.75),(251.0,0.75),(250.0,0.5),(100.0,0.5)] {
            w.bodies[0].damage.hull=hull;
            assert!((w.bodies[0].max_accel()-base*factor).abs()<1e-12);
            w.set_thrust(BodyId(0),Vec2::new(base,0.0)).unwrap();
            assert!((w.bodies[0].trajectory.last().thrust.length()-base*factor).abs()<1e-12);
        }
        w.bodies[0].damage.systems[S::Propulsion as usize]=D::Damaged;
        assert_eq!(w.bodies[0].max_accel(),0.0);
        w.bodies[0].damage.systems[S::Power as usize]=D::Damaged;
        assert_eq!(w.bodies[0].max_accel(),0.0);
        w.bodies[0].damage.systems[S::Power as usize]=D::Intact;
        w.bodies[0].damage.systems[S::Propulsion as usize]=D::Intact;
        w.bodies[0].damage.hull=501.0;
        assert_eq!(w.bodies[0].max_accel(),base,"hull recovery restores thrust capacity");
    }
    #[test]
    fn power_failure_drifts_with_backup_sensors_and_power_destruction_kills_with_hull_remaining() {
        use crate::damage::{System as S,Condition as D};
        let (mut w,c)=beam_trial();
        w.set_thrust(BodyId(0),Vec2::new(G0,0.0)).unwrap();
        w.bodies[0].damage.systems[S::Power as usize]=D::Damaged;
        w.guide(BodyId(0));
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        assert_eq!(w.bodies[0].sensor_effectiveness(),[1.0,1.0]);
        assert_eq!(w.bodies[0].operating_effectiveness(S::Crew),1.0);
        assert_eq!(w.bodies[0].operating_effectiveness(S::Repair),1.0);
        assert!(!w.ping(BodyId(0)));
        assert_eq!(w.fire_beam(BodyId(0),c),Err(OrderError::PowerOrHeat));
        assert_eq!(w.queue_launch(BodyId(0),c,Payload::Nuclear),Err(OrderError::PowerOrHeat));
        w.bodies[0].damage.systems[S::Power as usize]=D::Destroyed;
        w.deliver(BodyId(0),0.0,1.0,Payload::Beam,BodyId(1));
        assert!(w.bodies[0].damage.hull>0.0);
        assert!(!w.bodies[0].alive_at(0.001));
    }
    #[test]
    fn dead_mind_stops_combat_and_lifeless_hulk_coasts_without_repair_or_sensors() {
        use crate::damage::{System as S,Condition as D};
        let (mut w,c)=beam_trial();
        w.set_thrust(BodyId(0),Vec2::new(G0,0.0)).unwrap();
        w.bodies[0].damage.systems[S::Mind as usize]=D::Destroyed;
        w.guide(BodyId(0));
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        assert_eq!(w.bodies[0].sensor_effectiveness(),[1.0,1.0]);
        assert!(!w.ping(BodyId(0)));
        assert_eq!(w.fire_beam(BodyId(0),c),Err(OrderError::PowerOrHeat));
        assert_eq!(w.queue_launch(BodyId(0),c,Payload::Nuclear),Err(OrderError::PowerOrHeat));
        w.bodies[0].damage.systems[S::Crew as usize]=D::Destroyed;
        w.bodies[0].damage.hull*=0.5;
        let hull=w.bodies[0].damage.hull;
        assert_eq!(w.set_heat_dump(BodyId(0),true),Err(OrderError::PowerOrHeat));
        w.advance_to(100.0);
        assert!(w.bodies[0].alive_at(100.0));
        assert_eq!(w.bodies[0].damage.hull,hull);
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        assert_eq!(w.bodies[0].sensor_effectiveness(),[0.0,0.0]);
        for system in S::ALL {assert_eq!(w.bodies[0].operating_effectiveness(system),0.0,"{system:?}");}
    }

    #[test]
    fn automatic_beams_and_thrust_stay_off_until_power_repair() {
        use crate::damage::{System as S,Condition as D};
        let (mut w,c)=beam_trial();
        w.set_thrust(BodyId(0),Vec2::new(G0,0.0)).unwrap();
        w.bodies[0].damage.systems[S::Power as usize]=D::Damaged;
        w.guide(BodyId(0));
        w.engage_beam(BodyId(0),Some(c)).unwrap();
        let shots=w.bodies[0].beam_emitted_j;
        w.advance_to(100.0);
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        assert_eq!(w.bodies[0].beam_emitted_j,shots);
        for s in [S::Active,S::Ecm,S::Eccm,S::Propulsion,S::Screens,S::PdMissiles,S::PdLaser,S::Beam,S::Launcher] {
            assert_eq!(w.bodies[0].operating_effectiveness(s),if s==S::Screens {0.5} else {0.0},"{s:?}");
        }
        w.advance_to(crate::damage::SYSTEM_REPAIR_SECONDS+1.0);
        assert_eq!(w.bodies[0].damage.state(S::Power),D::Intact);
        assert!(w.bodies[0].trajectory.last().thrust.length()>0.0);
    }
    #[test]
    fn exhausted_ui_budget_keeps_pending_simulation_events() {
        let (mut w,c)=beam_trial();
        w.fire_beam(BodyId(0),c).unwrap();
        w.advance_until_alert_budgeted(5.0,None,Some(std::time::Instant::now()));
        assert_eq!(w.time(),0.0);
        assert!(w.hits.is_empty());
        w.advance_to(5.0);
        assert!(!w.hits.is_empty(),"budget yield must not drop the pending beam arrival");
    }

    #[test]
    fn screens_can_leak_small_hits_without_losing_energy() {
        let (mut w,_)=beam_trial();
        w.bodies[1].screen_up=true;w.bodies[1].thermal.field=1.0;
        let mut leaks=0;
        for _ in 0..400 {
            w.bodies[1].damage=crate::damage::Damage::default();
            w.deliver(BodyId(1),0.0,1e10,Payload::Beam,BodyId(0));
            let hit=w.hits.last().unwrap();
            let d=w.bodies[1].damage;
            let absorbed=(d.hull_max-d.hull+d.armour_max-d.armour)*crate::damage::JOULES_PER_HP;
            assert!((hit.screened_j+absorbed-hit.energy_j).abs()<1.0);
            if d.hull<d.hull_max {leaks+=1;assert!((hit.energy_j-hit.screened_j-1e8).abs()<1.0);}
        }
        assert!((5..40).contains(&leaks),"small leak probability: {leaks}/400");
    }

    #[test]
    fn automatic_beams_repeat_and_cease_fire_cancels_pending_shots() {
        let (mut w, c) = beam_trial();
        w.engage_beam(BodyId(0), Some(c)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j, SHIP_BEAM_ENERGY_J.value);
        w.advance_to(SHIP_BEAM_RECHARGE_S.value - 0.01);
        assert_eq!(w.bodies[0].beam_emitted_j, SHIP_BEAM_ENERGY_J.value);
        w.advance_to(SHIP_BEAM_RECHARGE_S.value);
        assert_eq!(w.bodies[0].beam_emitted_j, 2.0 * SHIP_BEAM_ENERGY_J.value);
        w.engage_beam(BodyId(0), None).unwrap();
        w.advance_to(40.0);
        assert_eq!(w.bodies[0].beam_emitted_j, 2.0 * SHIP_BEAM_ENERGY_J.value);
    }

    #[test]
    fn automatic_beams_hold_on_stale_tracks_and_power_limits() {
        let (mut w,c)=beam_trial();
        w.time=TRACK_STALE_S.value+1.0;
        w.engage_beam(BodyId(0),Some(c)).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j,0.0);
        let (mut w,c)=beam_trial();
        w.bodies[0].thermal.capacitor_j=0.0;
        assert_eq!(w.fire_beam(BodyId(0),c),Err(OrderError::PowerOrHeat));
        assert_eq!(w.bodies[0].beam_emitted_j,0.0);
        w.bodies[0].thermal.capacitor_j=BEAM_CAPACITOR_J.value;
        w.bodies[0].thermal.heat_j=BEAM_HEAT_LIMIT_J.value;
        assert_eq!(w.fire_beam(BodyId(0),c),Err(OrderError::PowerOrHeat));
    }

    #[test]
    fn ship_beams_travel_at_c_and_survive_the_emitter() {
        let (mut w, c) = beam_trial();
        w.fire_beam(BodyId(0), c).unwrap();
        w.advance_to(0.9);
        assert!(w.hits.is_empty());
        w.destroy(BodyId(0), 0.9, LossCause::Impact(0));
        w.advance_to(2.0);
        let hit = w.hits.first().expect("emitted light still hits");
        assert!((hit.t - 1.0).abs() < 0.001);
        assert!(hit.energy_j > 1e12 && hit.energy_j <= SHIP_BEAM_ENERGY_J.value);
        assert!(w.bodies[1].damage.hull<100.0,"surviving target still takes damage from the emitted pulse");
    }

    #[test]
    fn ship_beams_use_tracks_and_require_a_ready_emitter() {
        let (mut w, c) = beam_trial();
        assert_eq!(w.fire_beam(BodyId(0), ContactId(99)), Err(OrderError::NoTrack));
        assert_eq!(w.bodies[0].beam_emitted_j, 0.0);
        w.bodies[0].armed = false;
        assert_eq!(w.fire_beam(BodyId(0), c), Err(OrderError::Unarmed));
        w.bodies[0].armed = true;
        w.bodies[0].magazine = [0; 2];
        // False track: the pulse must follow the estimate, not snap onto truth.
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap().x[1] += 10_000.0;
        w.fire_beam(BodyId(0), c).unwrap();
        assert_eq!(w.fire_beam(BodyId(0), c), Err(OrderError::BeamRecharging));
        w.advance_to(SHIP_BEAM_RECHARGE_S.value);
        assert!(w.hits.is_empty(), "bad fire-control solution misses");
        w.fire_beam(BodyId(0), c).unwrap();
        assert_eq!(w.bodies[0].beam_emitted_j, 2.0 * SHIP_BEAM_ENERGY_J.value);
        assert_eq!(w.bodies[0].magazine, [0; 2]);
    }

    #[test]
    fn a_beam_laid_on_a_system_group_lands_half_and_falls_back_to_the_hull_at_range() {
        use weapon_fit::BeamAim;
        let fire=|aim:BeamAim,range_ls:f64| {
            let (mut w,c)=beam_trial();
            let base=w.state(BodyId(0),0.0).unwrap().pos;
            w.bodies[1].trajectory=Trajectory::new(0.0,State {pos:base+Vec2::new(range_ls*LIGHT_SECOND,0.0),vel:Vec2::ZERO});
            // The fixture's one light-second fix would otherwise be averaged into the new range.
            w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.clear();
            w.perceptions.get_mut(&FactionId(0)).unwrap().ingest(Observation {detection:crate::sensors::DetectionLevel::Resolved,
                contact:c,sensor:BodyId(0),origin:base,emitted_at:0.0,sensor_received_at:0.0,decider_received_at:0.0,
                measurement:Measurement::BearingRange {bearing:0.0,range:range_ls*LIGHT_SECOND,sigma_bearing:1e-10,sigma_range:1e-5},
                snr:1e9,source:Source::Echo},&w.system);
            w.set_beam_aim(BodyId(0),aim).unwrap();
            w.fire_beam(BodyId(0),c).unwrap();
            w.advance_to(range_ls+2.0);
            w.hits[0]
        };
        let (hull,drive)=(fire(BeamAim::Hull,1.0),fire(BeamAim::Drive,1.0));
        assert!(hull.hull_damage>0.0);
        let landed=drive.energy_j/hull.energy_j;
        assert!((landed-BEAM_AIMED_ENERGY_FRACTION.value).abs()<0.02,"an aimed pulse lands {landed} of an unaimed one");
        assert!(drive.hull_damage<0.6*hull.hull_damage && drive.hull_damage>0.0);
        // Past the aimed range the same order is an ordinary shot at the hull.
        let (far_hull,far_drive)=(fire(BeamAim::Hull,4.0),fire(BeamAim::Drive,4.0));
        assert!((far_drive.energy_j/far_hull.energy_j-1.0).abs()<0.02);
        let (mut w,_)=beam_trial();
        w.bodies[0].ship_class=Some(ShipClass::Picket);
        assert_eq!(w.set_beam_aim(BodyId(0),BeamAim::Drive),Err(OrderError::Unarmed),"a picket has no main beam to lay");
    }

    #[test]
    fn a_heat_beam_warms_the_target_without_holing_it_and_passes_no_screen() {
        use weapon_fit::BeamAim;
        let (mut w,c)=beam_trial();
        w.set_beam_aim(BodyId(0),BeamAim::Heat).unwrap();
        w.fire_beam(BodyId(0),c).unwrap();
        w.advance_to(2.0);
        let hit=w.hits[0];
        assert!(hit.energy_j>0.0 && hit.screened_j==0.0);
        assert_eq!((hit.hull_damage,hit.armour_damage,hit.system_hit),(0.0,0.0,None));
        assert_eq!(w.bodies[1].damage.hull,w.bodies[1].damage.hull_max);
        // Every joule that arrived is in the tank. Nothing is multiplied and nothing is lost.
        assert!((w.bodies[1].thermal.captured_j-hit.energy_j).abs()<hit.energy_j*1e-9+1.0,"{} vs {}",w.bodies[1].thermal.captured_j,hit.energy_j);
        assert!(w.bodies[1].thermal.balance_error().abs()<100.0);
        // Behind a raised screen a heat beam is an ordinary screened hit: same field loss, same heat.
        let screened=|aim:BeamAim| {
            let (mut w,c)=beam_trial();
            w.bodies[1].screen_up=true;w.bodies[1].controls.screens=controls::Mode::On;w.bodies[1].thermal.field=1.0;
            w.set_beam_aim(BodyId(0),aim).unwrap();
            w.fire_beam(BodyId(0),c).unwrap();
            w.advance_to(2.0);
            (w.hits[0].screened_j,w.bodies[1].thermal.captured_j,w.bodies[1].damage.hull)
        };
        assert_eq!(screened(BeamAim::Heat),screened(BeamAim::Hull));
    }

    #[test]
    fn ship_beam_energy_enters_screens_and_obeys_occlusion() {
        let (mut w, c) = beam_trial();
        w.bodies[1].screen_up = true;
        w.bodies[1].controls.screens=controls::Mode::On;
        w.bodies[1].thermal.field = 1.0; // This fixture starts with an established field.
        w.fire_beam(BodyId(0), c).unwrap();
        w.advance_to(2.0);
        assert!(w.bodies[1].thermal.heat_j > 0.0);
        assert_eq!(w.bodies[1].hull_j, 0.0);
        let credited=w.hits[0].screened_j*screen_heat_multiplier();
        assert!((w.bodies[1].thermal.captured_j-credited).abs()<credited*1e-9+1.0);
        assert!(w.bodies[1].thermal.balance_error().abs() < 100.0);

        let (mut w, c) = beam_trial();
        // Insert a star directly in the shot path after establishing the test track.
        let midpoint = (w.state(BodyId(0), 0.0).unwrap().pos + w.state(BodyId(1), 0.0).unwrap().pos) * 0.5;
        w.system.bodies[0].orbit = crate::celestial::Orbit::Fixed(midpoint);
        w.system.bodies[0].radius = 1000.0;
        w.system.bodies[0].gm = 0.0;
        w.fire_beam(BodyId(0), c).unwrap();
        w.advance_to(2.0);
        assert!(w.hits.is_empty(), "celestial body blocks the beam");
    }

    #[test]
    fn absorbed_missile_damage_transfers_immediately_to_master_heat() {
        for payload in Payload::ALL {
            let (mut w, _) = beam_trial();
            w.bodies[1].screen_up=true;
            w.bodies[1].thermal.field=1.0;
            w.deliver(BodyId(1),0.0,1e5,payload,BodyId(0));
            let credited=1e5*screen_heat_multiplier();
            assert!((w.bodies[1].thermal.heat_j-credited).abs()<1.0);
            assert!((w.bodies[1].thermal.captured_j-credited).abs()<1.0);
            assert_eq!(w.bodies[1].hull_j,0.0);
            let (mut bare, _) = beam_trial();
            bare.bodies[1].has_screen=false;
            bare.deliver(BodyId(1),0.0,1e12,payload,BodyId(0));
            assert_eq!(bare.hits[0].screened_j,0.0);
            assert!(bare.bodies[1].hull_j>0.0);
        }
    }

    #[test]
    fn ship_beam_spreading_reduces_coupled_energy() {
        let energy = |distance: f64| {
            let (mut w, c) = beam_trial();
            let origin = w.state(BodyId(0), 0.0).unwrap().pos;
            let pos = origin + Vec2::new(distance * LIGHT_SECOND, 0.0);
            w.bodies[1].trajectory = Trajectory::new(0.0, State { pos, vel: Vec2::ZERO });
            w.bodies[1].screen_up = true;
            let tr = w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
            tr.x[0] = pos.x;
            tr.x[1] = pos.y;
            w.fire_beam(BodyId(0), c).unwrap();
            w.advance_to(distance + 1.0);
            assert!(w.bodies[0].beam_emitted_j>0.0,"even ineffective manual shots consume energy");
            w.hits.iter().map(|h|h.energy_j).sum::<f64>()
        };
        assert_eq!(beam_range_factor(6.0*LIGHT_SECOND),1.0);
        assert_eq!(beam_range_factor(8.0*LIGHT_SECOND),0.5);
        assert_eq!(beam_range_factor(10.0*LIGHT_SECOND),0.0);
        assert!(energy(2.0)>energy(6.0));assert!(energy(6.0)>energy(8.0));
        assert_eq!(energy(11.0),0.0);
    }

    #[test]
    fn battleship_size_signature_is_twice_frigate_and_routine_heat_is_bounded() {
        let mut frigate=crate::scenario::transport_intercept_class(42,ShipClass::Frigate).bodies[1].clone();
        let mut battleship=crate::scenario::transport_intercept_class(42,ShipClass::Battleship).bodies[1].clone();
        for b in [&mut frigate,&mut battleship] {
            b.thermal.heat_j=0.65*SHIP_HEAT_LIMIT_J*b.thermal.capacity_scale;
            b.controls.ecm_active=true;
            b.trajectory=Trajectory::new(0.0,State {pos:Vec2::ZERO,vel:Vec2::ZERO});
            b.trajectory.set_thrust(0.0,Vec2::new(37.5*G0,0.0)).unwrap();
        }
        let small=frigate.emissivity_factors(0.0).value();let large=battleship.emissivity_factors(0.0).value();
        assert!((large/small-2.0).abs()<1e-10);assert!((2.0..3.0).contains(&large));
        battleship.thermal.dumping=true;assert!((battleship.emissivity_factors(0.0).value()/large-10.0).abs()<1e-10);
    }

    #[test]
    fn classes_are_symmetric_and_rotation_is_simulation_timed() {
        for class in ShipClass::COMBAT {
            let w=crate::scenario::transport_intercept_class(42,class);
            for id in [1,2] {
                let b=&w.bodies[id];assert_eq!(b.ship_class,Some(class));assert_eq!(b.magazine,class.magazine());
                assert_eq!(b.point_defence.unwrap().lasers,class.pd_lasers());assert_eq!(b.damage.hull_max,1000.0*class.scale());assert_eq!(b.interceptor_battery.unwrap().rounds,class.interceptors());
                assert!(b.max_accel()<=class.max_g()*G0+1e-9);
            }
            let mut b=w.bodies[1].clone();b.facing=0.0;b.facing_at=0.0;b.turn_target=std::f64::consts::PI;
            assert!(b.heading_at(class.turn_seconds()*0.5).x.abs()<1e-10);
            assert!((b.heading_at(class.turn_seconds()).x+1.0).abs()<1e-10);
        }
        assert!(ShipClass::Cruiser.magazine()[1]<ShipClass::Battleship.magazine()[1]);
    }

    #[test]
    fn resolved_launcher_flares_without_giving_away_rounds_and_acquired_markers_persist() {
        let (mut w,target)=beam_trial();
        // The target already has a full track on the launcher.
        let launcher=w.contact_id(FactionId(1),BodyId(0));
        let origin=w.state(BodyId(1),w.time).unwrap().pos;
        let rel=w.state(BodyId(0),w.time).unwrap().pos-origin;
        w.perceptions.get_mut(&FactionId(1)).unwrap().ingest(Observation {
            contact:launcher,sensor:BodyId(1),origin,emitted_at:w.time,sensor_received_at:w.time,decider_received_at:w.time,
            source:Source::Emission,detection:sensors::DetectionLevel::Resolved,snr:100.0,
            measurement:Measurement::BearingRange {bearing:bearing_of(rel),range:rel.length(),sigma_range:1.0,sigma_bearing:1e-8}},&w.system);
        let missile=w.launch(BodyId(0),target,Payload::Nuclear).unwrap();
        assert!(w.bodies[0].activity.residue(w.time)>0.);
        assert!(!w.association.contains_key(&(FactionId(1),missile)));
        w.refresh_missile_contact(FactionId(1),missile);
        let contact=w.association[&(FactionId(1),missile)];
        assert_eq!(w.perceptions[&FactionId(1)].contacts[&contact].detection(w.time),sensors::DetectionLevel::Resolved);
        // No further launcher evidence or sensor acquisition is needed.
        w.time=TRACK_LOST_S.value+100.0;
        w.refresh_resolved_missiles();
        let c=&w.perceptions[&FactionId(1)].contacts[&contact];
        assert_eq!(c.detection(w.time),sensors::DetectionLevel::Resolved);
        assert!((c.estimate(w.time,&w.system).unwrap().pos()-w.state(missile,w.time).unwrap().pos).length()<1e-6);
        w.bodies[0].missile_ready_at[Payload::Nuclear.index()]=w.time;
        let hidden=w.launch(BodyId(0),target,Payload::Nuclear).unwrap();
        assert!(!w.association.contains_key(&(FactionId(1),hidden)),"expired launcher resolution must not expose a new launch");
    }

    #[test]
    fn only_actual_launches_add_residue_and_silence_cannot_erase_it() {
        let (mut w, c) = beam_trial();
        let id = BodyId(0);
        w.bodies[0].ship_class = Some(ShipClass::Cruiser);
        w.bodies[0].magazine = [20, 20];
        w.queue_launch(id, c, Payload::Nuclear).unwrap();
        let first = w.historical_signature(id, 0.).unwrap().launch_residue;
        let mut single = crate::signature::Activity::default();
        single.launch(0.);
        assert!((first - 6. * single.residue(0.)).abs() < 1e-9);
        w.queue_launch(id, c, Payload::Nuclear).unwrap();
        assert_eq!(w.bodies[0].activity.residue(0.), first);
        w.set_emcon(id, true).unwrap();
        assert_eq!(w.bodies[0].missile_queued, [0, 0]);
        assert_eq!(w.bodies[0].emissivity_factors(0.).launch_residue, first);
        assert_eq!(w.bodies[0].activity.residue(crate::signature::RESIDUE_HALF_LIFE_S), first * 0.5);
    }

    #[test]
    fn volleys_are_synchronized_spaced_and_damage_reduces_count_not_cadence() {
        let (mut w,c)=beam_trial();w.bodies[0].ship_class=Some(ShipClass::Battleship);w.bodies[0].magazine=[20,20];
        w.queue_launch(BodyId(0),c,Payload::Nuclear).unwrap();
        let rounds:Vec<_>=w.bodies.iter().filter(|b|b.missile.is_some()).collect();assert_eq!(rounds.len(),8);
        for pair in rounds.windows(2) {
            assert_eq!(pair[0].trajectory.start(),pair[1].trajectory.start());
            let separation=(pair[0].trajectory.last().pos-pair[1].trajectory.last().pos).length();
            assert!((separation-LIGHT_SECOND).abs()<1e-6);
        }
        w.queue_launch(BodyId(0),c,Payload::Nuclear).unwrap();assert_eq!(w.bodies[0].missile_queued[1],8);
        w.bodies[0].damage.systems[crate::damage::System::Launcher as usize]=crate::damage::Condition::Damaged;
        assert_eq!(w.bodies[0].volley_size(Payload::Nuclear),4);assert_eq!(w.bodies[0].volley_size(Payload::Kinetic),12);
        w.advance_to(MISSILE_LAUNCH_INTERVAL_S.value);
        assert_eq!(w.bodies.iter().filter(|b|b.missile.is_some()).count(),12);
        assert_eq!(w.bodies[0].missile_queued[1],0);assert_eq!(w.bodies[0].magazine[1],8);
        assert_eq!(w.bodies[0].missile_ready_at[1],120.0);
    }

    #[test]
    fn a_wing_beam_uses_its_own_range_fix() {
        let wing_x = 0.5 * AU;
        let mut w = World::new(sun(), vec![
            ship("Flagship", 0, Vec2::ZERO, Vec2::ZERO, Vec2::ZERO),
            ship("Wing", 0, Vec2::new(wing_x, 0.0), Vec2::ZERO, Vec2::ZERO),
            ship("Enemy", 1, Vec2::new(wing_x + 2.0 * LIGHT_SECOND, 0.0), Vec2::ZERO, Vec2::ZERO),
        ], 0.0, 7);
        for b in &mut w.bodies {
            b.controls.ecm = controls::Mode::Off;
            b.controls.screens = controls::Mode::Off;
            b.screen_up = false;
            b.damage.armour = 0.0;
            b.damage.armour_max = 0.0;
        }
        // Long enough for the wing's own fixes, and short of the flagship round trip.
        w.advance_to(90.0);
        let enemy = w.contact_id(FactionId(0), BodyId(2));
        assert!(w.local_pictures.get(&BodyId(1)).is_some_and(|p| p.contacts.contains_key(&enemy)), "the wing measured the ship in front of it");
        w.perceptions.get_mut(&FactionId(0)).unwrap().ingest(Observation {
            detection: crate::sensors::DetectionLevel::Resolved,
            contact: enemy,
            sensor: BodyId(0),
            origin: Vec2::ZERO,
            emitted_at: 0.0,
            sensor_received_at: 0.0,
            decider_received_at: 0.0,
            measurement: Measurement::BearingRange { bearing: 0.0, range: wing_x, sigma_bearing: 1e-6, sigma_range: 1.0 },
            snr: 10.0,
            source: Source::Emission,
        }, &w.system);
        let before = w.bodies[2].damage.hull;
        w.engage_beam(BodyId(1), Some(enemy)).unwrap();
        w.advance_to(120.0);
        assert!(w.bodies[1].beam_emitted_j > 0.0, "the wing fired");
        let landed = w.hits.iter().filter(|h| h.body == BodyId(2)).map(|h| h.energy_j).sum::<f64>();
        assert!(landed > 1e12, "a flagship picture has not arrived; landed {landed:.3e} J, hull {before} -> {}", w.bodies[2].damage.hull);
    }

    #[test]
    fn spinal_requires_battleship_alignment_and_has_long_cooldown() {
        let (mut w,c)=beam_trial();
        assert_eq!(w.fire_spinal(BodyId(0),c),Err(OrderError::Unarmed));
        let b=&mut w.bodies[0];b.ship_class=Some(ShipClass::Battleship);b.thermal.capacity_scale=8.0;b.thermal.capacitor_multiplier=2.0;b.thermal.capacitor_j=b.thermal.capacitor_capacity();
        b.facing=std::f64::consts::PI;b.turn_target=b.facing;
        assert_eq!(w.fire_spinal(BodyId(0),c),Err(OrderError::InvalidTarget));
        w.bodies[0].face_toward(0.0,Vec2::new(1.0,0.0));w.time=30.0;
        repeat_fix(&mut w, c);
        assert_eq!(w.fire_spinal(BodyId(0),c),Err(OrderError::InvalidTarget));
        w.time=60.0;
        repeat_fix(&mut w, c);
        assert!(w.fire_spinal(BodyId(0),c).is_ok());
        assert_eq!(w.bodies[0].spinal_ready_at,180.0);
        assert!(w.combat_events(None).iter().any(|e|e.kind==CombatKind::SpinalPulse && e.aim.is_some()));
        assert_eq!(w.bodies[0].beam_emitted_j,40.0*SHIP_BEAM_ENERGY_J.value);
        assert_eq!(w.fire_spinal(BodyId(0),c),Err(OrderError::BeamRecharging));
        assert!(w.bodies[0].thermal.balance_error().abs()<1e3);
    }

    #[test]
    fn only_two_offensive_missile_types_are_launchable() {
        let (mut w,c)=beam_trial();
        assert_eq!(Payload::ALL.len(),2);
        assert_eq!(w.launch(BodyId(0),c,Payload::Beam),Err(OrderError::InvalidTarget));
        assert_eq!(w.queue_launch(BodyId(0),c,Payload::Beam),Err(OrderError::InvalidTarget));
    }

    #[test]
    fn nuclear_round_strikes_once_on_entering_envelope_and_is_removed() {
        let (mut w,c)=beam_trial();
        w.bodies[1].damage.hull=1e6;w.bodies[1].damage.hull_max=1e6;
        let m=w.launch(BodyId(0),c,Payload::Nuclear).unwrap();
        let due=w.probability_flights[&m].due;
        w.advance_to(due+1.0);
        assert!(w.bodies[m.0 as usize].trajectory.end().is_some_and(|t|t<due));
        let count=|w:&World|w.refinement.truth_events.iter().filter(|e|e.kind==CombatKind::NuclearBurst && e.own_body==Some(m)).count();
        assert_eq!(count(&w),1);
        w.advance_to(due+100.0);assert_eq!(count(&w),1);
    }

    #[test]
    fn nuclear_pumped_laser_can_strike_while_closing_inside_its_envelope() {
        let (mut w, c) = beam_trial();
        let target = w.state(BodyId(1), 0.0).unwrap().pos;
        let m = w.launch(BodyId(0), c, Payload::Nuclear).unwrap();
        w.bodies[m.0 as usize].trajectory = Trajectory::new(0.0, State {
            pos: target + Vec2::new(-1000.0, 1000.0), vel: Vec2::new(1000.0, 0.0),
        });
        w.time = 0.5;
        w.guide_missile(m);
        assert!(w.bodies[m.0 as usize].trajectory.end().is_some());
    }

    #[test]
    fn nuclear_salvo_finishes_its_pass_after_the_target_is_destroyed() {
        let (mut w, c) = beam_trial();
        w.bodies[0].magazine = [10; 2];
        for _ in 0..10 { w.queue_launch(BodyId(0), c, Payload::Nuclear).unwrap(); }
        w.advance_to(4000.0);
        let alive: Vec<_> = w.bodies.iter().filter(|b| b.kind == BodyKind::Missile && b.alive_at(w.time()))
            .map(|b| (&b.name, b.missile.unwrap().phase, b.missile.unwrap().dv_left)).collect();
        assert!(w.bodies[1].trajectory.end().is_some(), "lead warhead hits");
        assert!(alive.is_empty(), "missiles should burst after their pass, not fly on: {alive:?}");
    }

    #[test]
    fn kinetic_attack_retires_at_contact_or_the_scheduled_deadline() {
        let (mut w,c)=beam_trial();
        let m=w.launch(BodyId(0),c,Payload::Kinetic).unwrap();
        let due=w.probability_flights[&m].due;
        w.advance_to(due+1.0);
        assert!(w.bodies[m.0 as usize].trajectory.end().is_some_and(|end|end<=due));
        let results=w.refinement.truth_events.iter().filter(|e|e.own_body==Some(m)
            && matches!(e.kind,CombatKind::MissileHit|CombatKind::MissileMiss)).count();
        assert_eq!(results,1,"exactly one attack result, no second pass");
    }

    #[test]
    fn missed_missiles_retire_even_with_fuel_and_a_dead_target() {
        {
            let payload=Payload::Kinetic;
            let (mut w, c) = beam_trial();
            let m = w.launch(BodyId(0), c, payload).unwrap();
            w.advance_to(0.1);
            w.destroy(BodyId(1), 0.1, LossCause::Impact(0));
            w.advance_to(4000.0);
            assert!(w.bodies[m.0 as usize].trajectory.end().is_some(), "{payload:?} should leave play after its pass");
            assert!(w.bodies[m.0 as usize].missile.unwrap().dv_left > 0.0, "removal must not require exhausting fuel");
        }
    }

    #[test]
    fn active_sensors_do_not_resolve_the_out_of_range_scenario_target() {
        let mut w = crate::scenario::transport_intercept();
        // Place the raider beyond the newly normalized envelopes, not the old
        // opening distance which now legitimately admits some ranged contacts.
        let pos=w.state(BodyId(1),0.0).unwrap().pos+Vec2::new(3.0*AU,0.0);
        w.bodies[2].trajectory=Trajectory::new(-3600.0,State {pos,vel:Vec2::ZERO});
        w.bodies[2].commanded=Vec2::ZERO;
        w.ping(BodyId(2));
        w.advance_to(4000.0);
        let p = w.perception(crate::scenario::RAIDER).unwrap();
        let echoes = p.log.iter().filter(|o| o.source == Source::Echo).count();
        assert_eq!(echoes,0,"out-of-range returns must not produce range fixes");
        // Passive approximate tracks of conspicuous platforms are independent
        // of whether this active pulse can identify them.
    }

    #[test]
    fn auto_evade_preserves_and_resumes_manual_and_navigation_orders() {
        for navigation in [false,true] {
            let (mut w,c)=beam_trial();let id=BodyId(0);
            let base=w.state(id,0.0).unwrap().pos;
            if navigation {w.set_move(id,base+Vec2::new(AU,0.0)).unwrap();}
            else {w.set_thrust(id,Vec2::new(2.0*G0,0.0)).unwrap();}
            let order=w.bodies[0].autopilot;
            let commanded=w.bodies[0].commanded;
            w.bodies[1].kind=BodyKind::Missile;
            let contact=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap();
            contact.resolved=true;
            contact.track.as_mut().unwrap().x=[base.x+40_000_000.0,base.y,-10000.0,0.0,0.0,0.0];
            w.guide(id);
            assert!(w.bodies[0].controls.evading);
            assert_eq!(w.bodies[0].autopilot,order);
            assert_eq!(w.bodies[0].commanded,commanded);
            assert!(w.bodies[0].trajectory.last().thrust.y.abs()>0.0);
            w.set_heat_dump(id,true).unwrap();
            assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO,"dump overrides automatic evasion");
            w.set_heat_dump(id,false).unwrap();
            assert!(w.bodies[0].controls.evading);
            w.set_system_mode(id,controls::ControlledSystem::Evade,controls::Mode::Off).unwrap();
            assert!(!w.bodies[0].controls.evading);
            assert_eq!(w.bodies[0].autopilot.map(|ap|ap.order),order.map(|ap|ap.order));
            assert!(w.bodies[0].trajectory.last().thrust.x>0.0);
            w.set_system_mode(id,controls::ControlledSystem::Evade,controls::Mode::Auto).unwrap();
            assert!(w.bodies[0].controls.evading);
            w.refinement.retired_contacts.insert((FactionId(0),c));
            w.guide(id);
            assert!(!w.bodies[0].controls.evading);
            assert!(w.bodies[0].trajectory.last().thrust.x>0.0);
            if !navigation {assert_eq!(w.bodies[0].trajectory.last().thrust,commanded);}
        }
    }

    #[test]
    fn evade_prioritizes_incoming_missiles_and_coasts_only_when_clear() {
        let (mut w,c)=beam_trial();
        w.set_tactical_range(BodyId(0),InterceptTarget::Contact(c),None).unwrap();
        let max=w.bodies[0].max_accel();
        let thrust=w.bodies[0].trajectory.last().thrust;
        assert!((thrust-Vec2::new(0.0,max)).length()<1e-6,"first evade burns off the bearing: {thrust:?}");
        assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::Manoeuvring);
        assert_eq!(w.bodies[0].controls.drift_side,Some((c.0 as u64,1.0)));
        w.bodies[1].kind=BodyKind::Missile;
        w.bodies.push(w.bodies[1].clone());
        let second=w.contact_id(FactionId(0),BodyId(2));
        let base=w.state(BodyId(0),0.0).unwrap().pos;
        let mut copy=w.perceptions[&FactionId(0)].contacts[&c].clone();
        copy.id=second;
        copy.last.contact=second;
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.insert(second,copy);
        for (contact,x,y,vx,vy) in [(c,40_000_000.0,0.0,-10000.0,0.0),(second,0.0,50_000_000.0,0.0,-10000.0)] {
            let c=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&contact).unwrap();
            c.resolved=true;
            c.track.as_mut().unwrap().x=[base.x+x,base.y+y,vx,vy,0.0,0.0];
        }
        w.guide(BodyId(0));
        let thrust=w.bodies[0].trajectory.last().thrust;
        assert!(thrust.x<=1e-6 && thrust.y.abs()>0.0);
        assert_eq!(w.bodies[0].controls.evasion.unwrap().0,c);
        assert!((thrust.length()-w.bodies[0].max_accel()).abs()<1e-8);
        w.refinement.retired_contacts.insert((FactionId(0),c));
        w.guide(BodyId(0));
        let thrust=w.bodies[0].trajectory.last().thrust;
        assert!(thrust.y<=1e-6 && thrust.x.abs()>0.0);
        assert_eq!(w.bodies[0].controls.evasion.unwrap().0,second);
        w.refinement.retired_contacts.insert((FactionId(0),second));
        w.guide(BodyId(0));
        let thrust=w.bodies[0].trajectory.last().thrust;
        assert!((thrust-Vec2::new(0.0,max)).length()<1e-6,"clear of missiles, the lateral burn resumes: {thrust:?}");
        assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::Manoeuvring);
        assert!(w.bodies[0].controls.evasion.is_none());
        assert_eq!(w.bodies[0].controls.drift_side,Some((c.0 as u64,1.0)));
        let park=|w:&mut World,vel:Vec2| {
            let t=w.time();
            let pos=w.state(BodyId(0),t).unwrap().pos;
            w.bodies[0].trajectory=Trajectory::new(t,State {pos,vel});
        };
        park(&mut w,Vec2::new(0.0,50.0));
        w.guide(BodyId(0));
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO,"lateral speed past the closing speed coasts");
        assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::Manoeuvring);
        assert_eq!(w.bodies[0].controls.drift_side,Some((c.0 as u64,1.0)));
        park(&mut w,Vec2::new(0.0,-5.0));
        w.guide(BodyId(0));
        let thrust=w.bodies[0].trajectory.last().thrust;
        assert!((thrust-Vec2::new(0.0,max)).length()<1e-6,"the locked side does not flip: {thrust:?}");
        assert_eq!(w.bodies[0].controls.drift_side,Some((c.0 as u64,1.0)));
        w.time=TRACK_STALE_S.value+w.time();
        w.guide(BodyId(0));
        assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::NoTrack);
        assert_eq!(w.bodies[0].controls.drift_side,Some((c.0 as u64,1.0)));
    }

    #[test]
    fn all_range_orders_close_on_bearings_then_hold_the_received_range() {
        for range in [Payload::Nuclear,Payload::Kinetic,Payload::Beam].map(autopilot::weapon_standoff) {
            let (mut w,c)=beam_trial();
            let origin=w.state(BodyId(0),0.0).unwrap().pos;
            let mut obs=w.perceptions[&FactionId(0)].contacts[&c].last;
            let original=obs;
            obs.detection=sensors::DetectionLevel::Bearing;
            obs.measurement=Measurement::Bearing {bearing:0.0,sigma:0.01};
            w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.remove(&c);
            w.perceptions.get_mut(&FactionId(0)).unwrap().ingest(obs,&w.system);
            w.set_tactical_range(BodyId(0),InterceptTarget::Contact(c),Some(range)).unwrap();
            assert!(w.bodies[0].trajectory.last().thrust.x>0.0,"close on bearing: {range}");
            // The first fix places the ship inside its selected separation: withdraw.
            w.perceptions.get_mut(&FactionId(0)).unwrap().ingest(original,&w.system);
            let contact=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap();
            let tr=contact.track.as_mut().unwrap();
            tr.x[0]=origin.x+range*0.5;tr.x[1]=origin.y;
            tr.x[2]=0.0;tr.x[3]=0.0;tr.x[4]=0.0;tr.x[5]=0.0;
            w.guide(BodyId(0));
            assert!(w.bodies[0].trajectory.last().thrust.x<0.0,"withdraw after fix: {range}");
            w.time=TRACK_STALE_S.value+1.0;
            w.guide(BodyId(0));
            assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO,"coast on stale evidence");
        }
    }

    #[test]
    fn each_payload_kills_an_unaware_target() {
        for payload in Payload::ALL {
            let (mut w, c) = beam_trial();
            w.bodies[1].controls.evade=controls::Mode::Off;
            // A fragile unarmoured target isolates payload delivery; combat
            // frigates intentionally survive individual penetrating hits.
            w.bodies[1].damage.hull=0.001;
            w.bodies[1].damage.hull_max=0.001;
            w.bodies[1].damage.armour=0.0;
            let m = w.launch(BodyId(0), c, payload).unwrap();
            // A perfect shot: this checks the payloads, not the spread.
            assert_eq!(w.bodies[0].magazine[payload.index()], 3);
            w.advance_to(8.0 * 3600.0);
            let loss = w.losses.iter().find(|l| l.body == BodyId(1));
            assert!(
                matches!(loss, Some(Loss { cause: LossCause::Missile { payload: p, .. }, .. }) if *p == payload),
                "{payload:?}: {:?}",
                w.losses
            );
            let used = delta_v_used(&w, m);
            assert!(used <= MISSILE_DELTA_V_KMS.value * 1.001, "{payload:?} used {used} km/s");
            assert!(w.outcome.is_none());
        }
    }

    /// Isolated delivery at the supplied closure, using the current weapon model
    /// and an initially resolved local fixture. Sensor acquisition is tested separately.
    fn closing_trial(vc:f64,payload:Payload,seed:u64)->bool {
        calibration::weapon_trial(payload,(vc*180.0).max(5.0*LIGHT_SECOND)/AU,vc,100.0,seed).damage_j>0.0
    }

    /// Range survey using the same calibrated launcher and ordinary in-flight sensing.
    fn range_trial(payload:Payload,range_km:f64,seed:u64)->bool {
        calibration::weapon_trial(payload,range_km/AU,0.01*crate::units::C,10.0,seed).damage_j>0.0
    }

    /// Survey reference ranges, not promises of a particular hit percentage.
    fn half_range(payload: Payload) -> f64 {
        match payload {
            Payload::Kinetic => 0.01 * AU,
            Payload::Nuclear => AU,
            Payload::Beam => 10.0 * AU,
        }
    }

    /// `LUMINAL_SURVEY_N` trials per point (default 40); `LUMINAL_SURVEY_AT` a comma list
    /// of range factors (default 0.3,1,3); `LUMINAL_SURVEY_PAYLOAD` one payload name.
    #[test]
    #[ignore]
    fn range_survey() {
        let n: u64 = std::env::var("LUMINAL_SURVEY_N").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
        let at: Vec<f64> = std::env::var("LUMINAL_SURVEY_AT")
            .ok()
            .map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect())
            .unwrap_or(vec![0.3, 1.0, 3.0]);
        let only = std::env::var("LUMINAL_SURVEY_PAYLOAD").ok();
        for payload in Payload::ALL.into_iter().filter(|p| only.as_deref().is_none_or(|o| o == p.name())) {
            for &f in &at {
                let r = f * half_range(payload);
                let clock = std::time::Instant::now();
                let hits = (0..n).filter(|&s| range_trial(payload, r, 1000 + s)).count();
                println!("{payload:?} at {:.3} AU: {hits}/{n} hits ({:.1} s)", r / AU, clock.elapsed().as_secs_f64());
            }
        }
    }

    #[test]
    #[ignore]
    fn closing_debug() {
        for (vc, p) in [(100.0, Payload::Kinetic)] {
            for seed in 100..101 {
                let hit = closing_trial(vc, p, seed);
                eprintln!("{p:?} {vc} seed {seed}: hit {hit}");
            }
        }
    }

    #[test]
    #[ignore]
    fn closing_speed_survey() {
        for payload in Payload::ALL {
            for vc in [100.0, 1_000.0, 3_000.0, 10_000.0, 30_000.0, 100_000.0] {
                let hits = (0..10).filter(|&s| closing_trial(vc, payload, 100 + s)).count();
                println!("{payload:?} closing {vc:>8.0} km/s: {hits}/10");
            }
        }
    }

    #[test]
    fn close_srm_launch_immediately_uses_terminal_guidance() {
        let (mut w,c)=beam_trial();
        let pos=w.state(BodyId(0),0.0).unwrap().pos+Vec2::new(4.0*LIGHT_SECOND,0.0);
        w.bodies[1].trajectory=Trajectory::new(0.0,State {pos,vel:Vec2::ZERO});
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.x[0]=pos.x;tr.x[1]=pos.y;
        let m=w.launch(BodyId(0),c,Payload::Kinetic).unwrap();
        w.bodies[m.0 as usize].sensors.passive=false;
        w.advance_to(12.0);
        assert!(w.bodies[m.0 as usize].missile.unwrap().active_seeker);
        assert_eq!(w.bodies[m.0 as usize].missile.unwrap().phase,Phase::Terminal);
        assert!(w.ping_emissions.iter().any(|(id,_)|*id==m));
    }

    #[test]
    fn missile_early_active_search_does_not_resolve_distant_targets() {
        let (mut w,c)=range(1.0);
        // A known initial solution isolates seeker/relay timing from search-cone
        // misses caused by the separately tested Approximate-contact ellipse.
        let target=w.state(BodyId(2),w.time).unwrap();
        let origin=w.state(BodyId(0),w.time).unwrap().pos;
        w.perceptions.get_mut(&FactionId(0)).unwrap().ingest(Observation {detection:sensors::DetectionLevel::Resolved,
            contact:c,sensor:BodyId(0),origin,emitted_at:w.time,sensor_received_at:w.time,decider_received_at:w.time,
            source:Source::Echo,snr:1e12,measurement:Measurement::BearingRange {bearing:bearing_of(target.pos-origin),range:(target.pos-origin).length(),sigma_range:0.01,sigma_bearing:1e-10}},&w.system);
        let tr=w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track.as_mut().unwrap();
        tr.x[2]=target.vel.x;tr.x[3]=target.vel.y;tr.x[4]=0.0;tr.x[5]=G0;
        let m=w.launch(BodyId(0),c,Payload::Kinetic).unwrap();
        assert_eq!(w.bodies[m.0 as usize].sensors,sensors::SensorSuite::MISSILE);
        w.bodies[m.0 as usize].sensors.passive=false;
        w.advance_to(61.0);
        assert!(w.ping_emissions.iter().any(|(id,_)|*id==m));
        w.bodies[m.0 as usize].missile.as_mut().unwrap().phase=Phase::Terminal;
        // Disable passive sensing so the next local fix must come from an echo.
        w.bodies[m.0 as usize].sensors.passive=false;
        w.guide_missile(m); // Run the phase change now, not at the previous burn cadence.
        w.advance_to(64.0);
        assert!(w.ping_emissions.iter().any(|(id,_)|*id==m));
        assert!(w.bodies[m.0 as usize].missile.unwrap().local_fix.is_none());
        let reports=&w.perception(FactionId(0)).unwrap().log;
        assert!(!reports.iter().any(|o|o.sensor==m && o.detection>=sensors::DetectionLevel::Resolved),
            "early search must not supply a long-range resolved report");
        w.bodies[m.0 as usize].sensors.active=false;
        assert!(!w.ping(m));
    }

    #[test]
    fn the_target_sees_the_missile_burn() {
        let (mut w, c) = range(1.0);
        let m = w.launch(BodyId(0), c, Payload::Kinetic).unwrap();
        w.advance_to(120.0);
        assert!(w.contact_truth(FactionId(1)).values().any(|b| *b == m), "missile drive detected");
    }

    #[test]
    fn direction_finding_cannot_detect_missile_burns_or_pings() {
        let (mut w, c) = range(1.0);
        w.bodies[1].sensors=sensors::SensorSuite {passive:false,active:false,direction_finding:true};
        let m = w.launch(BodyId(0), c, Payload::Kinetic).unwrap();
        assert!(w.ping(m));
        w.advance_to(120.0);
        let contacts=w.contact_truth(FactionId(1));
        assert!(!w.perception(FactionId(1)).unwrap().log.iter().any(|o|
            contacts.get(&o.contact)==Some(&m) && matches!(o.measurement,Measurement::Bearing {..})),
            "missile burns and seeker pings must not produce direction-finding reports");
    }

    #[test]
    fn uncertain_contacts_allow_missile_launch_and_bearing_search() {
        let (mut w,c)=beam_trial();
        w.time=TRACK_STALE_S.value+1.0;
        let m=w.launch(BodyId(0),c,Payload::Nuclear).expect("stale LRM estimate is still launchable");
        assert!(w.bodies[m.0 as usize].missile.is_some());

        let (mut w,c)=beam_trial();
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.get_mut(&c).unwrap().track=None;
        w.bodies[1].ship_class=Some(ShipClass::Battleship);
        w.snapshot_platform(BodyId(1),0.0);
        w.queue_launch(BodyId(0),c,Payload::Nuclear).expect("bearing-only contact is launchable");
        let m=BodyId((w.bodies.len()-1) as u32);
        w.bodies[m.0 as usize].sensors.passive=false;
        w.guide_missile(m);
        w.advance_to(MISSILE_RESPONSE_S.value+0.001);
        assert!(w.bodies[m.0 as usize].trajectory.last().thrust.length()>0.0,"search must fly down the received bearing");
        assert!(w.bodies[m.0 as usize].missile.unwrap().local_fix.is_none());
        w.advance_to(1.1); // Target is one light-second away; its first light must arrive.
        w.bodies[m.0 as usize].sensors.passive=true;
        w.guide_missile(m);
        assert!(w.bodies[m.0 as usize].missile.unwrap().local_fix.is_some(),"terminal seeker may acquire inside 0.1 AU after local light arrives");
        assert_eq!(w.bodies[m.0 as usize].missile.unwrap().phase,Phase::Terminal);
    }

    #[test]
    fn nuclear_round_is_safe_beside_its_launcher() {
        let (mut w,c)=beam_trial();
        let m=w.launch(BodyId(0),c,Payload::Nuclear).unwrap();
        w.probability_flights.get_mut(&m).unwrap().due=0.0;
        w.guide_missile(m);
        assert!(w.hits.is_empty(),"unarmed warhead must not destroy its own launcher");
    }

    #[test]
    fn launching_needs_a_track_and_missiles() {
        let (mut w, c) = range(1.0);
        assert_eq!(w.launch(BodyId(0), ContactId(99), Payload::Kinetic), Err(OrderError::NoTrack));
        w.bodies[0].magazine = [0; 2];
        assert_eq!(w.launch(BodyId(0), c, Payload::Kinetic), Err(OrderError::EmptyMagazine));
    }

    #[test]
    fn rapid_clicks_queue_independent_srm_and_lrm_launchers() {
        let (mut w, c) = beam_trial();
        w.bodies[0].magazine = [10; 2];
        for p in [Payload::Kinetic, Payload::Nuclear, Payload::Nuclear, Payload::Kinetic] {
            w.queue_launch(BodyId(0), c, p).unwrap();
        }
        assert_eq!(w.bodies[0].magazine, [9, 9]);
        assert_eq!(w.bodies[0].missile_queued, [1, 1]);
        w.advance_to(29.999);
        assert_eq!(w.bodies.iter().filter(|b| b.kind == BodyKind::Missile).count(), 2);
        w.advance_to(60.0);
        let shots: Vec<_> = w.bodies.iter().filter_map(|b| b.missile.map(|m| (b.trajectory.start(), m.payload))).collect();
        assert_eq!(shots, vec![(0.0, Payload::Kinetic), (0.0, Payload::Nuclear), (30.0, Payload::Kinetic), (60.0, Payload::Nuclear)]);
        assert_eq!(w.bodies[0].magazine, [8, 8]);
        assert_eq!(w.bodies[0].missile_queued, [0; 2]);
    }

    #[test]
    fn queued_shots_reserve_ammo_without_consuming_other_types() {
        let (mut w, c) = beam_trial();
        w.bodies[0].magazine = [10; 2];
        assert_eq!(w.queue_launch(BodyId(0), ContactId(999), Payload::Nuclear), Err(OrderError::NoTrack));
        for _ in 0..10 { w.queue_launch(BodyId(0), c, Payload::Nuclear).unwrap(); }
        assert_eq!(w.queue_launch(BodyId(0), c, Payload::Nuclear), Err(OrderError::EmptyMagazine));
        assert_eq!(w.bodies[0].magazine, [10, 9]);
        assert_eq!(w.bodies[0].missile_queued, [0, 9]);
        w.queue_launch(BodyId(0), c, Payload::Kinetic).unwrap();
        assert_eq!(w.bodies[0].missile_queued, [0, 9]);
        // Lose the track before queued shots fire: reserved ammunition is released.
        for b in &mut w.bodies {b.sensors=sensors::SensorSuite {passive:false,active:false,direction_finding:false};}
        w.relays.clear();
        w.perceptions.get_mut(&FactionId(0)).unwrap().contacts.remove(&c);
        w.advance_to(MISSILE_LAUNCH_INTERVAL_S.value);
        assert_eq!(w.bodies[0].magazine, [9, 9]);
        assert_eq!(w.bodies[0].missile_queued, [0, 8]);
    }

    #[test]
    fn match_approaches_a_bearing_only_contact_but_flyby_requires_range() {
        let base = Vec2::new(2.0 * AU, 0.0);
        let specs = vec![
            ship("Alone", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("Burner", 1, base + Vec2::new(2.0*AU, 0.0), Vec2::ZERO, Vec2::new(0.0, 5.0 * G0)),
        ];
        let mut w = World::new(sun(), specs, 3600.0, 1);
        w.bodies[0].sensors.passive=false;
        w.advance_to(1200.0); // Allow the 2 AU light-travel delay for drive emission.
        let c = *w.contact_truth(FactionId(0)).keys().next().unwrap();
        assert_eq!(w.set_intercept(BodyId(0), InterceptTarget::Contact(c)), Ok(()));
        assert!(w.bodies[0].trajectory.last().thrust.x>0.0,"MATCH approaches the bearing");
        assert_eq!(w.set_flyby(BodyId(0), InterceptTarget::Contact(c)), Err(OrderError::NoTrack));
    }

    #[test]
    fn a_lone_passive_ship_localizes_within_ef_scaled_range() {
        let base = Vec2::new(20.0 * AU, 0.0);
        let mut w = World::new(sun(), vec![
            ship("Observer", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("Burner", 1, base + Vec2::new(0.01 * AU, 0.0), Vec2::ZERO, Vec2::new(0.0, 10.0 * G0)),
        ], 600.0, 42);
        w.advance_to(600.0);
        let p = w.perception(FactionId(0)).unwrap();
        let track = p.contacts.values().next().unwrap().track.as_ref().unwrap();
        assert!(track.updates > 10);
        let truth = w.bodies[1].trajectory.state_at(track.t).unwrap();
        assert!((track.pos() - truth.pos).length() < 5.0 * track.pos_cov()[0][0].max(track.pos_cov()[1][1]).sqrt());
        assert!(p.log.iter().all(|o| o.source == Source::Emission));
    }

    #[test]
    fn active_ranging_and_exposure_arrive_at_light_speed() {
        let base = Vec2::new(20.0 * AU, 0.0);
        let mut w = World::new(sun(), vec![
            ship("Pinger", 0, base, Vec2::ZERO, Vec2::new(0.0, 10.0 * G0)),
            ship("Observer", 1, base + Vec2::new(0.01*AU, 0.0), Vec2::ZERO, Vec2::ZERO),
        ], 1200.0, 42);
        // Multiple returns avoid depending on a single probabilistic detection.
        for _ in 0..10 { w.ping(BodyId(0)); }
        w.advance_to(4.0);
        assert!(w.perception(FactionId(1)).unwrap().log.iter().all(|o| o.source != Source::Ping));
        w.advance_to(20.0);
        let observer = w.perception(FactionId(1)).unwrap();
        assert!(observer.log.iter().any(|o| o.source == Source::Ping && o.detection==sensors::DetectionLevel::Resolved && matches!(o.measurement, Measurement::BearingRange { .. })),"a close ping is a position, signature {:?}, log {:?}",w.historical_signature(BodyId(0),0.0),observer.log);
        let ping=observer.log.iter().find(|o|o.source==Source::Ping).unwrap();
        let echo=w.perception(FactionId(0)).unwrap().log.iter().find(|o|o.source==Source::Echo).unwrap();
        assert!(ping.sensor_received_at>=0.01*AU/crate::units::C-0.01);
        assert!(echo.sensor_received_at>ping.sensor_received_at);
    }

    #[test]
    fn a_ping_inside_the_boosted_lock_is_a_firing_solution_without_a_class() {
        use sensors::DetectionLevel as D;
        let base=Vec2::new(30.0*AU,0.0);
        let range=1.4*AU;
        let mut w=World::new(sun(),vec![
            ship("Pinger",0,base,Vec2::ZERO,Vec2::new(0.0,10.0*G0)),
            ship("Observer",1,base+Vec2::new(range,0.0),Vec2::ZERO,Vec2::ZERO),
        ],3000.0,42);
        for _ in 0..8 {assert!(w.ping(BodyId(0)));}
        w.advance_to(range/crate::units::C+10.0);
        let p=w.perception(FactionId(1)).unwrap();
        let pings:Vec<_>=p.log.iter().filter(|o|o.source==Source::Ping).collect();
        assert!(pings.iter().any(|o|o.detection==D::Resolved && matches!(o.measurement,Measurement::BearingRange {..})));
        assert!(pings.iter().all(|o|o.detection!=D::Identity));
        let c=p.contacts.values().next().unwrap();
        assert_eq!(c.detection(w.time),D::Resolved);
        assert!(c.track.is_some());
        assert!(!c.resolved,"the pulse does not name the hull");
        let id=*p.contacts.keys().next().unwrap();
        assert!(w.known_damage(FactionId(1),id).is_none());
    }

    #[test]
    fn a_distant_ping_stays_a_bearing() {
        use sensors::DetectionLevel as D;
        let base=Vec2::new(40.0*AU,0.0);
        let range=20.0*AU;
        let mut w=World::new(sun(),vec![
            ship("Pinger",0,base,Vec2::ZERO,Vec2::new(0.0,10.0*G0)),
            ship("Observer",1,base+Vec2::new(range,0.0),Vec2::ZERO,Vec2::ZERO),
        ],15000.0,42);
        for _ in 0..8 {assert!(w.ping(BodyId(0)));}
        w.advance_to(range/crate::units::C+40.0);
        let p=w.perception(FactionId(1)).unwrap();
        let pings:Vec<_>=p.log.iter().filter(|o|o.source==Source::Ping).collect();
        assert!(!pings.is_empty(),"the pulse outruns passive bearing range");
        assert!(pings.iter().all(|o|o.detection==D::Bearing && matches!(o.measurement,Measurement::Bearing {..})));
        let c=p.contacts.values().next().unwrap();
        assert!(c.track.is_none() && !c.resolved);
    }

    #[test]
    fn flyby_of_a_crossing_ship_makes_one_pass_then_coasts() {
        let base = Vec2::new(20.0 * AU, 0.0);
        for velocity in [Vec2::new(0., 480.), Vec2::new(260., -320.)] {
            let mut w = World::new(sun(), vec![
                ship("Pilot", 0, base, Vec2::ZERO, Vec2::ZERO),
                ship("Crossing", 0, base + Vec2::new(2e6, 0.), velocity, Vec2::ZERO),
            ], 60., 1);
            w.set_flyby(BodyId(0), InterceptTarget::Own(BodyId(1))).unwrap();
            let mut distance=f64::INFINITY;
            for step in 1..=800 {
                w.advance_to(step as f64 * 5.);
                let me=w.state(BodyId(0),w.time()).unwrap();
                let other=w.state(BodyId(1),w.time()).unwrap();
                distance=distance.min((me.pos-other.pos).length());
                if w.bodies[0].autopilot.unwrap().status==AutopilotStatus::Passed {break;}
            }
            assert!(distance<20_000., "missed by {distance} km, drift {velocity:?}");
            assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::Passed);
            w.advance_to(4800.);
            assert_eq!(w.bodies[0].trajectory.last().thrust,Vec2::ZERO);
        }
    }

    #[test]
    fn flyby_retains_closing_speed_and_can_switch_to_matching() {
        let base = Vec2::new(20.0 * AU, 0.0);
        let specs = vec![
            ship("Chaser", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("Target", 0, base + Vec2::new(1e6, 0.0), Vec2::ZERO, Vec2::ZERO),
        ];
        let mut w = World::new(sun(), specs, 60.0, 1);
        w.set_flyby(BodyId(0), InterceptTarget::Own(BodyId(1))).unwrap();
        w.advance_to(1200.0);
        assert!(matches!(w.bodies[0].autopilot.unwrap().status, AutopilotStatus::Closing {..}));
        let own=w.state(BodyId(0),w.time()).unwrap();
        let target=w.state(BodyId(1),w.time()).unwrap();
        assert!(w.bodies[0].trajectory.last().thrust.dot(target.pos-own.pos)>0.0);
        w.advance_to(1600.0);
        let speed = w.state(BodyId(0), w.time()).unwrap().vel.length();
        assert!(speed > 1000.0, "flyby must not brake: {speed}");
        assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::Passed);
        assert_eq!(w.bodies[0].trajectory.last().thrust, Vec2::ZERO);
        w.advance_to(1800.0);
        assert_eq!(w.bodies[0].autopilot.unwrap().status,AutopilotStatus::Passed);
        assert_eq!(w.bodies[0].trajectory.last().thrust, Vec2::ZERO);
        w.set_intercept(BodyId(0), InterceptTarget::Own(BodyId(1))).unwrap();
        w.advance_to(12000.0);
        assert_eq!(w.bodies[0].autopilot.unwrap().status, AutopilotStatus::Holding);
        assert!((w.state(BodyId(0), w.time()).unwrap().vel - w.state(BodyId(1), w.time()).unwrap().vel).length() < 1.0);
    }

    #[test]
    fn escort_scenario_ends_with_the_transport_or_the_raider() {
        let mut w=crate::scenario::transport_intercept_debug_seeded(91);
        w.destroy(BodyId(1),0.0,LossCause::Impact(0));
        assert!(w.outcome.is_none(),"the transport can still get through without its escort");
        w.destroy(BodyId(0),0.0,LossCause::Impact(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner,crate::scenario::RAIDER,"the transport lost is the escort lost");
        let mut w=crate::scenario::transport_intercept_debug_seeded(91);
        let goal=w.objective.as_ref().unwrap().center;
        w.bodies[0].trajectory=Trajectory::new(0.0,State {pos:goal,vel:Vec2::ZERO});
        w.check_objective(BodyId(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner,crate::scenario::ESCORT,"arrival wins with the raider still alive");
        let mut w=crate::scenario::transport_intercept_debug_seeded(91);
        w.destroy(BodyId(2),0.0,LossCause::Impact(0));
        assert_eq!(w.outcome.as_ref().unwrap().winner,crate::scenario::ESCORT);
    }

    #[test]
    fn prehistory_arrives_near_the_requested_state() {
        let sys = sun();
        let pos = Vec2::new(AU, 0.0);
        let vel = Vec2::new(0.0, 29.78);
        let traj = ballistic_history(&sys, State { pos, vel }, Vec2::ZERO, 3600.0);
        let s = traj.state_at(0.0).unwrap();
        assert!((s.pos - pos).length() < 1.0, "{}", (s.pos - pos).length());
        assert!(traj.state_at(-3500.0).is_some());
    }

    #[test]
    fn burning_ship_is_triangulated_and_cold_ship_is_not_seen() {
        let base = Vec2::new(2.0 * AU, 0.0);
        let specs = vec![
            ship("A", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("B", 0, base + Vec2::new(0.0, 3.0 * LIGHT_SECOND), Vec2::ZERO, Vec2::ZERO),
            ship("Burner", 1, base + Vec2::new(30.0 * LIGHT_SECOND, 10.0 * LIGHT_SECOND), Vec2::ZERO, Vec2::new(0.0, 5.0 * G0)),
            ship("Cold", 1, base + Vec2::new(6.0*AU, 0.0), Vec2::ZERO, Vec2::ZERO),
        ];
        let mut w = World::new(sun(), specs, 3600.0, 7);
        w.advance_to(600.0);
        let p = w.perception(FactionId(0)).unwrap();
        let truth = w.contact_truth(FactionId(0));
        assert_eq!(truth.len(), 1, "only the burner is detected");
        let (cid, _) = truth.iter().next().unwrap();
        let track = p.contacts[cid].track.as_ref().expect("two sensors triangulate");
        let t_e = track.t;
        let real = w.bodies[2].trajectory.state_at(t_e).unwrap().pos;
        let err = (track.pos() - real).length();
        let sigma = track.pos_cov()[0][0].max(track.pos_cov()[1][1]).sqrt();
        assert!(err < 5.0 * sigma + 1000.0, "err {err} sigma {sigma}");
        assert!(p.contacts[cid].last.emitted_at < 600.0 - 25.0, "seen light-delayed");
    }

    #[test]
    fn active_ping_ranges_a_cold_target_and_reveals_the_pinger() {
        let base = Vec2::new(2.0 * AU, 0.0);
        let specs = vec![
            ship("Pinger", 0, base, Vec2::ZERO, Vec2::ZERO),
            ship("Cold", 1, base + Vec2::new(3.0 * LIGHT_SECOND, 0.0), Vec2::ZERO, Vec2::ZERO),
        ];
        let mut w = World::new(sun(), specs, 3600.0, 3);
        // Cold ships at 3 ls are visible passively too; that is fine. Check echo use.
        w.ping(BodyId(0));
        w.advance_to(60.0);
        let echo = w.perception(FactionId(0)).unwrap().log.iter().any(|o| o.source == Source::Echo);
        let seen = w.perception(FactionId(1)).unwrap().log.iter().any(|o| o.source == Source::Ping);
        assert!(echo && seen,"active transmission exposes even a cold pinger");
        let p = w.perception(FactionId(0)).unwrap();
        let t = p.contacts.values().next().unwrap().track.as_ref().unwrap();
        let truth = w.state(BodyId(1), t.t).unwrap().pos;
        let sigma = t.pos_cov()[0][0].max(t.pos_cov()[1][1]).sqrt();
        assert!((t.pos() - truth).length() < 5.0 * sigma, "one pulse must yield a statistically consistent fix");
    }

    #[test]
    fn one_ping_uses_resolution_tiers_within_its_detection_envelope() {
        use sensors::DetectionLevel as D;
        for seed in 0..4 {
            for (range,level) in [(0.06*AU,D::Identity),(0.139*AU,D::Identity),(0.141*AU,D::Resolved),(0.69*AU,D::Resolved),(0.71*AU,D::Resolved),(1.99*AU,D::Resolved),(2.01*AU,D::Approximate),(4.99*AU,D::Approximate),(5.01*AU,D::None)] {
                let base=Vec2::new(20.0*AU,0.0);
                let mut w=World::new(sun(),vec![
                    ship("Pinger",0,base,Vec2::ZERO,Vec2::ZERO),
                    ship("Target",1,base+Vec2::new(range,0.0),Vec2::ZERO,Vec2::ZERO),
                ],3000.0,seed);
                for b in &mut w.bodies {b.controls.ecm=controls::Mode::Off;b.controls.screens=controls::Mode::Off;}
                w.bodies[0].sensors.passive=false;
                w.bodies[0].sensors.direction_finding=false;
                assert!(w.ping(BodyId(0)));
                w.advance_to(2.0*range/crate::units::C+20.0);
                let p=w.perception(FactionId(0)).unwrap();
                let echoes:Vec<_>=p.log.iter().filter(|o|o.source==Source::Echo).collect();
                if level==D::None {assert!(echoes.is_empty());}
                else {
                    assert!(!echoes.is_empty(),"missing echo at {range}");
                    assert!(echoes.iter().all(|o|o.detection==level),"wrong tier at {range}: {echoes:?}");
                    assert!(echoes.iter().all(|o|matches!(o.measurement,Measurement::BearingRange {..})));
                    assert_eq!(p.contacts.values().any(|c|c.resolved),level>=D::Resolved);
                }
            }
        }
    }

    #[test]
    fn the_sun_blocks_the_view() {
        let specs = vec![
            ship("Watcher", 0, Vec2::new(-AU, 0.0), Vec2::ZERO, Vec2::ZERO),
            ship("Burner", 1, Vec2::new(AU, 0.0), Vec2::ZERO, Vec2::new(0.0, 50.0 * G0)),
        ];
        let mut w = World::new(sun(), specs, 3600.0, 3);
        w.advance_to(100.0);
        assert!(w.contact_truth(FactionId(0)).is_empty());
    }

    #[test]
    fn deterministic_across_warp() {
        let run = |chunks: usize| {
            let base = Vec2::new(2.0 * AU, 0.0);
            let specs = vec![
                ship("A", 0, base, Vec2::ZERO, Vec2::ZERO),
                ship("B", 0, base + Vec2::new(0.0, 3.0 * LIGHT_SECOND), Vec2::ZERO, Vec2::ZERO),
                ship("Burner", 1, base + Vec2::new(60.0 * LIGHT_SECOND, 20.0 * LIGHT_SECOND), Vec2::ZERO, Vec2::new(0.0, 5.0 * G0)),
            ];
            let mut w = World::new(sun(), specs, 3600.0, 9);
            for i in 1..=chunks {
                w.advance_to(1200.0 * i as f64 / chunks as f64);
            }
            let p = w.perception(FactionId(0)).unwrap();
            p.contacts.values().next().and_then(|c| c.track.as_ref()).map(|t| t.x)
        };
        assert_eq!(run(1), run(97));
    }
}

#[cfg(test)]
#[path = "combat_regression.rs"]
mod combat_regression;
