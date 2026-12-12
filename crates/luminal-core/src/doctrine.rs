//! Deterministic doctrine consuming exactly the player's restricted view.
//! No world, target identity, or spectator access is available here.
use crate::session::{BodyView, ContactView, Command, InterceptTarget, Payload, View};
use crate::params::*;
use crate::units::{AU,G0};
use crate::world::{BodyKind,ShipClass,Stance};
use std::collections::BTreeMap;

/// Defenders leave the prize only once a tracked ship is this close to it.
const SCREEN_LEASH: f64 = 1.5 * AU;
/// Matched drives cannot be run down, so the quarry fights inside this range.
const EVADE_CATCH: f64 = 0.1 * AU;
/// Rounds kept for the close fight. Outside kinetic range, standoff lasts only while more than this remain.
const LONG_RANGE_RESERVE: u32 = 4;
/// A picket a few AU ahead of its flagship is still the same fleet.
const CAPITAL_GROUP_AU: f64 = 3.0;
/// A held intercept changes only for a ship this much slower. Track speed chatters by less.
const CAPITAL_SLOWER_BY: f64 = 1_000.0;

#[derive(Default)]
pub struct Doctrine {
    retreating:std::collections::BTreeSet<crate::world::BodyId>,
    targets:BTreeMap<crate::world::BodyId,crate::mind::ContactId>,
    probe_at: BTreeMap<crate::world::BodyId, f64>,
    ping_at: BTreeMap<crate::world::BodyId, f64>,
    salvo_at: BTreeMap<crate::world::BodyId, f64>,
    /// Ships already braking onto an unscreened prize, and the contact they are braking for.
    closing: BTreeMap<crate::world::BodyId,crate::mind::ContactId>,
    /// The doctrine as it stood before the braking run-in, kept as the opponent for A/B surveys.
    legacy: bool,
}

/// Margin on the stopping distance. The track is delayed and the brake is not instant.
const RUN_IN_MARGIN: f64 = 1.3;

/// A full-thrust run at an unscreened prize has to turn into a stop somewhere. Past this
/// point the speed can no longer be shed before the weapons envelope, and the ship crosses
/// it in seconds, then spends hours coming back.
///
/// The whole relative velocity has to go, not only the closing part. The stop is planned at
/// the thrust the radiators can sustain, because a brake this long is run at heat balance,
/// not at the class maximum.
fn run_in_due(ship:&BodyView,track:&crate::session::TrackView,standoff:f64,class:ShipClass)->bool {
    let delta=track.pos-ship.pos;
    let range=delta.length();
    if range<=standoff {return true;}
    let relative=ship.vel-track.vel;
    if relative.dot(delta)<=0.0 {return false;}
    let brake=cruise_g(&ship.thermal,class).min(ship.thermal_rated_accel/G0).max(1.0)*G0;
    // A prize braking for its exit is opening the speed difference while this ship closes it.
    // Only what is left of the drive after matching that sheds the relative speed.
    let matched=if track.accel.dot(track.vel)<0.0 {track.accel.dot(relative.normalized())} else {0.0};
    let brake=(brake+matched).clamp(0.3*brake,brake);
    let stop=relative.dot(relative)/(2.0*brake);
    range-standoff<=RUN_IN_MARGIN*stop
}

/// Earliest predicted encounter along an accelerating route to the transport.
/// Only received positions/velocities are used; no hidden target IDs or orders.
fn blocking_encounter(ship:&BodyView,transport:&ContactView,escort:&ContactView)->Option<f64> {
    let destination=transport.track.as_ref()?;
    let threat=escort.track.as_ref()?;
    let relative=destination.pos-ship.pos;
    let acceleration=SHIP_MAX_ACCEL_G.value*G0;
    let closing=(ship.vel-destination.vel).dot(relative.normalized());
    let eta=((closing*closing+2.0*acceleration*relative.length()).sqrt()-closing)/acceleration;
    let eta=eta.max(1.0);
    let burn=(relative+(destination.vel-ship.vel)*eta)*(2.0/(eta*eta));
    let uncertainty=3.0*(threat.cov[0][0].max(0.0)+threat.cov[1][1].max(0.0)).sqrt();
    let envelope=Payload::Nuclear.engagement_range()+uncertainty;
    let separation=|t:f64|ship.pos+ship.vel*t+burn*(0.5*t*t)-(threat.pos+threat.vel*t);
    let mut previous=separation(0.0);
    for step in 1..=64 {
        let t=eta*step as f64/64.0;
        let current=separation(t);
        let delta=current-previous;
        let fraction=(-previous.dot(delta)/delta.dot(delta).max(1e-12)).clamp(0.0,1.0);
        if (previous+delta*fraction).length()<=envelope {
            return Some(eta*(step as f64-1.0+fraction)/64.0);
        }
        previous=current;
    }
    None
}

fn choose_target<'a>(view:&'a View,ship:&BodyView,previous:Option<crate::mind::ContactId>)->(Option<&'a ContactView>,bool) {
    let attacker=view.objective.as_ref().is_some_and(|o|o.attacker==ship.faction);
    let hunt_prize=attacker && view.objective.as_ref().is_some_and(|o|o.prize.is_some());
    let mut contacts:Vec<_>=view.contacts.iter().filter(|c|!c.stale && c.track.is_some()
        && !c.resolved_missile && !c.decoy && !matches!(c.resolved_kind,Some(BodyKind::Probe))
        && (hunt_prize || !matches!(c.resolved_kind,Some(BodyKind::Station)))).collect();
    // The station is the raid. Shoot it once no ship is still inside the screen leash.
    if hunt_prize {
        if let Some(station)=contacts.iter().copied().find(|c|c.resolved_kind==Some(BodyKind::Station)) {
            let at=station.track.as_ref().unwrap().pos;
            let guarded=contacts.iter().copied().any(|c|c.resolved_kind==Some(BodyKind::Ship)
                && (c.track.as_ref().unwrap().pos-at).length()<=SCREEN_LEASH);
            if !guarded {return (Some(station),true);}
        }
        contacts.retain(|c|c.resolved_kind!=Some(BodyKind::Station));
    }
    let nearest=||contacts.iter().copied().min_by(|a,b|
        (a.track.as_ref().unwrap().pos-ship.pos).length().total_cmp(&(b.track.as_ref().unwrap().pos-ship.pos).length()));
    // A battle has no transport to run down. Until identity range every track is
    // unidentified, and the one nearest the enemy's start is not the ship in front.
    // Chasing that nearest picket brakes for its pass and then spends the watch
    // accelerating again, and a capital that goes alone meets the other fleet's screen.
    // Outside nuclear range the whole fleet holds the slow ship in the forward group.
    if view.objective.as_ref().is_some_and(|o|o.stance==Stance::Battle) {
        if let Some(chosen)=capital_intercept(&contacts,ship,previous) {return (Some(chosen),attacker);}
        return (nearest(),attacker);
    }
    if !attacker {return (nearest(),false);}
    let transport=contacts.iter().copied().filter(|c|c.resolved_class==Some(ShipClass::Transport))
        .min_by(|a,b|(a.track.as_ref().unwrap().pos-ship.pos).length().total_cmp(&(b.track.as_ref().unwrap().pos-ship.pos).length()))
        .or_else(||contacts.iter().copied().filter(|c|c.resolved_class.is_none()).min_by(|a,b| {
            let exit=view.objective.as_ref().unwrap().center;
            (a.track.as_ref().unwrap().pos-exit).length().total_cmp(&(b.track.as_ref().unwrap().pos-exit).length())
        }));
    let Some(transport)=transport else {return (nearest(),true);};
    // A pack splits. Its heaviest ship takes on whatever blocks the way; the others go for the convoy.
    let senior=view.bodies.iter().filter(|b|b.faction==ship.faction && b.kind==BodyKind::Ship && b.armed && b.controllable)
        .max_by(|a,b|a.ship_class.map_or(0.0,|c|c.scale()).total_cmp(&b.ship_class.map_or(0.0,|c|c.scale())).then(b.id.0.cmp(&a.id.0)))
        .map(|b|b.id);
    if transport.resolved_class==Some(ShipClass::Transport) && senior.is_some_and(|id|id!=ship.id) {return (Some(transport),false);}
    let blocker=contacts.iter().copied().filter(|c|c.id!=transport.id && c.resolved_class!=Some(ShipClass::Transport))
        .filter_map(|escort|blocking_encounter(ship,transport,escort).map(|at|(escort,at)))
        .min_by(|a,b|a.1.total_cmp(&b.1));
    if let Some((escort,_))=blocker {(Some(escort),true)} else {(Some(transport),false)}
}

/// Outside nuclear range, the ship the fleet can actually meet. A held target stays
/// until a much slower one is in the forward group, or any contact reaches nuclear range.
fn capital_intercept<'a>(contacts:&[&'a ContactView],ship:&BodyView,previous:Option<crate::mind::ContactId>)->Option<&'a ContactView> {
    let range_of=|c:&ContactView|(c.track.as_ref().unwrap().pos-ship.pos).length();
    let speed_of=|c:&ContactView|c.track.as_ref().unwrap().vel.length();
    let nearest=contacts.iter().copied().min_by(|a,b|range_of(a).total_cmp(&range_of(b)))?;
    if range_of(nearest)<=Payload::Nuclear.engagement_range() {return Some(nearest);}
    let window=range_of(nearest)+CAPITAL_GROUP_AU*AU;
    let slowest=contacts.iter().copied().filter(|c|range_of(c)<=window).min_by(|a,b|
        speed_of(a).total_cmp(&speed_of(b)).then_with(||range_of(a).total_cmp(&range_of(b))));
    if let Some(prev)=previous && let Some(held)=contacts.iter().copied().find(|c|c.id==prev)
        && let Some(slow)=slowest && speed_of(slow)+CAPITAL_SLOWER_BY>=speed_of(held) {return Some(held);}
    slowest
}

/// Keep outside the station's ranging/ping footprint where practical. Direction
/// finding can still see a burning ship farther out; this is risk reduction.
fn station_detour(ship:&BodyView,site:&crate::world::SensorSite,destination:crate::kinematics::Vec2)->Option<crate::kinematics::Vec2> {
    use crate::kinematics::Vec2;

    // Avoid the close precision-sensor zone, never chase an expanding heat signature.
    // A station is a tactical risk, not a mission-ending exclusion radius.
    let radius=if site.sensors.active {1.5*AU} else if site.sensors.passive {AU} else {0.0};
    if radius<=0.0 {return None;}
    let relative=ship.pos-site.pos;
    let distance=relative.length();
    let direction=if distance>1.0 {relative.normalized()} else {Vec2::new(1.0,0.0)};
    if distance<radius {return Some(site.pos+direction*(radius*1.1));}
    let route=destination-ship.pos;
    let closest=(-relative.dot(route)/route.dot(route).max(1.0)).clamp(0.0,1.0);
    if (relative+route*closest).length()>=radius {return None;}
    if (destination-site.pos).length()<radius {return Some(site.pos+direction*(radius*1.1));}
    let side=Vec2::new(-direction.y,direction.x);
    let tangent=radius/distance;
    let lateral=(1.0-tangent*tangent).max(0.0).sqrt();
    let a=site.pos+(direction*tangent+side*lateral)*(radius*1.1);
    let b=site.pos+(direction*tangent-side*lateral)*(radius*1.1);
    Some(if (a-destination).length()<(b-destination).length() {a} else {b})
}

/// Burn toward a point, and coast only when a timed run is already on a vector that arrives.
fn press_course(out:&mut Vec<Command>,hide_on_coast:bool,b:&BodyView,point:crate::kinematics::Vec2,running:bool,time_left:Option<f64>,class:ShipClass) {
    let toward=point-b.pos;
    let distance=toward.length();
    let direction=if distance>1.0 {toward.normalized()} else {crate::kinematics::Vec2::new(1.0,0.0)};
    let closing=b.vel.dot(direction);
    let aligned=b.vel.length()>1.0 && distance>1.0 && b.vel.normalized().dot(direction)>0.7;
    let arrives=match time_left {
        Some(left)=>left>0.0 && closing>1.0 && distance/closing<=left,
        None=>aligned,
    };
    let coast=running && aligned && arrives;
    if coast {
        if b.autopilot.is_some() || b.thrust.length()>1e-6 {
            // Going dark is the moment for a decoy: it carries the burn on, and the hunter's track with it.
            if hide_on_coast && b.decoys>0 && b.thrust.length()>1e-6 {out.push(Command::DeployDecoy {body:b.id});}
            out.push(Command::Coast {body:b.id});
            if hide_on_coast && !b.thermal.dumping && b.thermal.heat_fraction() < 0.5 {
                out.push(Command::Emcon { body: b.id, silent: true });
            }
        }
    } else if running {
        if b.controls.emcon.is_some() { out.push(Command::Emcon { body: b.id, silent: false }); }
        let thrust=direction*class.max_g()*G0;
        let burning=b.autopilot.is_none() && (b.thrust-thrust).length()<thrust.length()*0.05;
        if !burning {out.push(Command::SetThrust {body:b.id,thrust});}
    } else {out.push(Command::MoveTo {body:b.id,point});}
}

/// A tracked ship, station, or missile inside nuclear range. Probes are not a reason to keep the radiators shut.
fn threat_in_reach(view:&View,ship:&BodyView)->bool {
    let reach=Payload::Nuclear.engagement_range();
    view.contacts.iter().any(|c| {
        if c.stale {return false;}
        if matches!(c.resolved_kind,Some(BodyKind::Probe)) {return false;}
        c.track.as_ref().is_some_and(|tr|(tr.pos-ship.pos).length()<=reach)
    })
}

fn cruise_g(thermal:&crate::thermal::Thermal,class:ShipClass)->f64 {
    let mut steady=*thermal;
    steady.dumping=false;
    // Equilibrium at a full tank: about 91% of class maximum, not the cold half-thrust balance.
    steady.sustainable_thrust_fraction()*class.max_g()
}

/// Past 70% heat, hold cruise and keep the radiators shut while something is still in reach.
/// Dump only in a clear picture. A sensor-site detour never opens the radiators, and its 20 g limit is left alone.
fn push_heat(out:&mut Vec<Command>,b:&BodyView,view:&View,detouring:bool) {
    if b.controls.emcon.is_some() { return; }
    let fraction=b.thermal.heat_fraction();
    let class=b.ship_class.unwrap_or(ShipClass::Frigate);
    let cruise=cruise_g(&b.thermal,class);
    let at_cruise=(b.drive_limit/G0-cruise).abs()<=0.01;
    if detouring {
        if b.thermal.dumping {out.push(Command::SetHeatDump {body:b.id,enabled:false});}
        return;
    }
    let nearby=threat_in_reach(view,b);
    if nearby && b.thermal.dumping {
        out.push(Command::SetHeatDump {body:b.id,enabled:false});
    } else if fraction>0.7 && !nearby && !b.thermal.dumping {
        out.push(Command::SetHeatDump {body:b.id,enabled:true});
    } else if b.thermal.dumping && fraction<0.25 {
        out.push(Command::SetHeatDump {body:b.id,enabled:false});
    }
    if fraction>0.7 && nearby {
        // Reissued so an earlier full-power limit in this same order list does not win.
        out.push(Command::SetDriveLimit {body:b.id,g:cruise});
    } else if at_cruise {
        out.push(Command::SetDriveLimit {body:b.id,g:class.max_g()});
    }
}

impl Doctrine {
    /// The previous doctrine, for measuring a change against what it replaced.
    pub fn legacy() -> Self { Self {legacy:true,..Self::default()} }

    pub fn orders(&mut self, view: &View) -> Vec<Command> {
        let mut out = vec![];
        if view.outcome.is_some() { return out; }
        // A second ranged ship contact implies an escort threat. Do not use
        // hidden ship names/loadouts to decide whether a frigate is present.
        let escort_known=view.contacts.iter().filter(|c|c.resolved_kind==Some(BodyKind::Ship)).count()>=2;
        for b in view.bodies.iter().filter(|b| b.kind == BodyKind::Ship && b.controllable && b.armed) {
            use crate::damage::{RepairGoal,System as S};
            let class=b.ship_class.unwrap_or(ShipClass::Frigate);
            let damage=&b.damage.damage;
            if b.jump.is_some() {continue;}
            let can_fight=crate::world::endgame::can_fight_again(class,damage,b.magazine);
            // Propulsion destroyed and nothing left inside beam range. A damaged hull still fights.
            let stranded=!crate::world::endgame::recoverable(damage,S::Propulsion)
                && !view.contacts.iter().filter(|c|!c.resolved_missile).any(|c|c.track.as_ref().is_some_and(|tr|
                    (tr.pos-b.pos).length()<=SHIP_BEAM_AUTO_RANGE_LS.value*crate::units::LIGHT_SECOND));
            if !can_fight || stranded {
                self.retreating.insert(b.id);
            }
            if self.retreating.contains(&b.id) {
                if damage.repair_goal!=RepairGoal::Escape {out.push(Command::SetRepairGoal {body:b.id,goal:RepairGoal::Escape});}
                if class.has_jump_drive() && b.damage.operating_effectiveness(S::Jump)>0.0 {
                    out.push(Command::Withdraw {body:b.id});
                } else if class.has_jump_drive() && crate::world::endgame::recoverable(damage,S::Jump)
                    && damage.hull/damage.hull_max.max(1.0)>=0.2 {
                    // Repair escape capability while opening range using received positions.
                    let away=view.contacts.iter().filter_map(|c|c.track.as_ref()).min_by(|a,c|
                        (a.pos-b.pos).length().total_cmp(&(c.pos-b.pos).length())).map_or(crate::kinematics::Vec2::new(1.0,0.0),|tr|(b.pos-tr.pos).normalized());
                    out.push(Command::MoveTo {body:b.id,point:b.pos+away*AU});
                    push_heat(&mut out,b,view,false);
                } else {out.push(Command::Surrender {body:b.id});}
                continue;
            }
            // The raid is done when the prize is gone. What is left is getting out before the relief arrives.
            if view.objective.as_ref().is_some_and(|o|o.extract && o.prize_taken && o.attacker==b.faction) && class.has_jump_drive() {
                out.push(Command::Withdraw {body:b.id});
                push_heat(&mut out,b,view,false);
                continue;
            }
            let goal=if b.damage.operating_effectiveness(S::Propulsion)==0.0 {RepairGoal::Automatic} else {RepairGoal::Fight};
            if damage.repair_goal!=goal {out.push(Command::SetRepairGoal {body:b.id,goal});}
            let (target,engage)=choose_target(view,b,self.targets.get(&b.id).copied());
            let objective=view.objective.as_ref().filter(|o|o.attacker==b.faction);
            let site=objective.and_then(|o|o.sensor_site.as_ref());
            let search_destination=objective.map(|o|o.center);
            let detour=site.filter(|_|target.is_none()).and_then(|site|station_detour(b,site,
                search_destination.unwrap_or(site.pos)));
            if site.is_some() {
                use crate::world::controls::{ControlledSystem,Mode};
                for (system,current,mode) in [
                    (ControlledSystem::Screens,b.controls.screens,if detour.is_some() {Mode::Off} else {Mode::Auto}),
                    (ControlledSystem::Ecm,b.controls.ecm,if detour.is_some() {Mode::Off} else {Mode::Auto}),
                    (ControlledSystem::Active,b.controls.active,Mode::Off),
                ] {if current!=mode {out.push(Command::SetSystemMode {body:b.id,system,mode});}}
                let drive=if detour.is_some() {20.0} else {SHIP_MAX_ACCEL_G.value};
                if (b.drive_limit/G0-drive).abs()>0.01 {out.push(Command::SetDriveLimit {body:b.id,g:drive});}
            }
            if let Some(point)=detour {
                out.push(Command::MoveTo {body:b.id,point});
                if b.beam_auto || b.beam_target.is_some() {out.push(Command::EngageBeam {body:b.id,target:None});}
                if b.missile_queued.iter().any(|n|*n>0) {out.push(Command::CancelLaunches {body:b.id});}
                push_heat(&mut out,b,view,true);
                continue;
            }
            let stance=view.objective.as_ref().map(|o|o.stance).unwrap_or(Stance::Intercept);
            let defending=view.objective.as_ref().is_some_and(|o|o.defender==b.faction);
            let screening=stance==Stance::Screen && defending;
            let running=stance==Stance::Evade && objective.is_some();
            let hunting=stance==Stance::Evade && defending;
            if screening {
                let obj=view.objective.as_ref().unwrap();
                let threatened=target.is_some_and(|c|(c.track.as_ref().unwrap().pos-obj.center).length()<=SCREEN_LEASH);
                if !threatened {
                    if let Some(prize)=obj.prize {
                        let following=matches!(b.autopilot.map(|ap|ap.order),Some(crate::world::Order::Follow {target,..}) if target==prize);
                        if !following {
                            out.push(Command::Follow {body:b.id,target:prize,offset:None});
                            out.push(Command::SetDriveLimit {body:b.id,g:class.max_g()});
                        }
                    }
                    push_heat(&mut out,b,view,false);
                    continue;
                }
            }
            if target.is_none() && let Some(point)=search_destination {
                let time_left=objective.and_then(|o|o.escape_by).map(|deadline|deadline-view.time);
                press_course(&mut out,!self.legacy,b,point,running,time_left,class);
                push_heat(&mut out,b,view,false);
                continue;
            }
            if running && target.is_none() {push_heat(&mut out,b,view,false);continue;}
            if target.is_none() && hunting {
                if let Some(point)=view.objective.as_ref().map(|o|o.center) {
                    press_course(&mut out,!self.legacy,b,point,false,None,class);
                }
            }
            if target.is_none() && view.time >= *self.ping_at.get(&b.id).unwrap_or(&0.0) {
                out.push(Command::Ping { body: b.id });
                self.ping_at.insert(b.id,view.time+BOT_PING_S.value);
            }
            if target.is_none() && b.probes>0 && view.time>=*self.probe_at.get(&b.id).unwrap_or(&0.0)
                && let Some((contact,bearing))=view.contacts.iter().filter(|c|!c.stale).flat_map(|c| c.bearings.iter().map(move |bearing|(c,bearing))).max_by(|a,b|a.1.emitted_at.total_cmp(&b.1.emitted_at)) {
                let direction=crate::kinematics::Vec2::new(bearing.bearing.cos(),bearing.bearing.sin());
                let destination=contact.track.as_ref().map(|track|track.pos).unwrap_or_else(|| b.pos+direction*bearing.max_range.max(1_000.0));
                out.push(Command::DeployProbe {body:b.id,direction,destination});
                self.probe_at.insert(b.id,view.time+PROBE_PING_INTERVAL_S.value);
            }
            let Some(c) = target else { push_heat(&mut out,b,view,false); continue };
            if self.targets.insert(b.id,c.id).is_some_and(|previous|previous!=c.id) {
                if b.missile_queued.iter().any(|n|*n>0) {out.push(Command::CancelLaunches {body:b.id});}
                self.salvo_at.remove(&b.id);
            }
            if self.closing.get(&b.id).is_some_and(|held|*held!=c.id) {self.closing.remove(&b.id);}
            let tr = c.track.as_ref().unwrap();
            let range = (tr.pos-b.pos).length();
            if !self.legacy && class!=ShipClass::Picket {
                use crate::world::weapon_fit::BeamAim;
                // A faster ship cannot be held at range. Its drive is the thing to hit.
                let aim=if c.resolved_class.is_some_and(|other|other.max_g()>class.max_g()) {BeamAim::Drive} else {BeamAim::Hull};
                if b.beam_aim!=aim {out.push(Command::SetBeamAim {body:b.id,aim});}
            }
            if class.has_projector() {
                use crate::world::weapon_fit::{BeamMode,support_worthwhile};
                let mode=if support_worthwhile(view,b,c) {BeamMode::Interference} else {BeamMode::Damage};
                if b.beam_mode!=mode {out.push(Command::SetBeamMode {body:b.id,mode});}
            }
            if !running && engage && range<2.0*AU && c.active_fire_control<0.5
                && view.time>=*self.ping_at.get(&b.id).unwrap_or(&0.0) {
                out.push(Command::Ping {body:b.id});
                self.ping_at.insert(b.id,view.time+BOT_PING_S.value);
            }
            if running && range>EVADE_CATCH {
                // On the clock, and dark: a hunter outside catch range is not a fight.
                if let Some(point)=view.objective.as_ref().map(|o|o.center) {
                    let time_left=objective.and_then(|o|o.escape_by).map(|deadline|deadline-view.time);
                    press_course(&mut out,!self.legacy,b,point,true,time_left,class);
                }
                push_heat(&mut out,b,view,false);
                continue;
            } else if running && b.controls.emcon.is_some() {
                out.push(Command::Emcon { body:b.id, silent:false });
            } else if hunting && range>EVADE_CATCH {
                // The region is won at its edge. Wait on the quarry's line, outside that edge.
                // Shots along the coast die in point defence, and the magazine is empty when the quarry arrives.
                if let Some(obj)=view.objective.as_ref() {
                    let from=tr.pos-obj.center;
                    let dir=if from.length()>1.0 {from.normalized()} else {crate::kinematics::Vec2::new(1.0,0.0)};
                    press_course(&mut out,!self.legacy,b,obj.center+dir*(obj.radius+EVADE_CATCH),false,None,class);
                }
                push_heat(&mut out,b,view,false);
                continue;
            } else if engage || running || defending {
                let kinetic=b.magazine[Payload::Kinetic.index()]>0 && crate::world::endgame::recoverable(damage,S::SrmLauncher);
                let nuclear=b.magazine[Payload::Nuclear.index()]>0 && crate::world::endgame::recoverable(damage,S::Launcher);
                // The long-range reserve is for the close fight. Holding the envelope with only those rounds left never starts it.
                let nuclear_standoff=nuclear && range>Payload::Kinetic.engagement_range()
                    && b.magazine[Payload::Nuclear.index()]>LONG_RANGE_RESERVE;
                let payload=if nuclear_standoff {Payload::Nuclear}
                    else if kinetic {Payload::Kinetic} else if nuclear {Payload::Nuclear} else {Payload::Beam};
                out.push(Command::KeepRange {body:b.id,target:InterceptTarget::Contact(c.id),
                    range:crate::autopilot::weapon_standoff(payload)});
            } else {
                // A clear run at the prize: full thrust, then a stop inside the envelope rather than a pass through it.
                let payload=if b.magazine[Payload::Nuclear.index()]>0 {Payload::Nuclear}
                    else if b.magazine[Payload::Kinetic.index()]>0 {Payload::Kinetic} else {Payload::Beam};
                let standoff=crate::autopilot::weapon_standoff(payload);
                if !self.legacy && (self.closing.contains_key(&b.id) || run_in_due(b,tr,standoff,class)) {
                    self.closing.insert(b.id,c.id);
                    out.push(Command::KeepRange {body:b.id,target:InterceptTarget::Contact(c.id),range:standoff});
                } else {out.push(Command::Flyby { body: b.id, target: InterceptTarget::Contact(c.id) });}
            }
            // Inside ten light-seconds a raised field is waited out while a long-range round can still break it.
            // SRMs do not count. They are the range the ship is already holding, and waiting on them
            // leaves the beam dark against a coasting target.
            let screen=c.damage.as_ref().map(|report|report.screen_available);
            let in_beam=range<10.0*crate::units::LIGHT_SECOND;
            let long_range_left=b.magazine[Payload::Nuclear.index()]>0 || b.missile_queued[Payload::Nuclear.index()]>0;
            let raised=in_beam && screen.is_some_and(|charge|charge>0.5);
            let screen_up=raised && long_range_left;
            let screen_down=(in_beam && screen.is_some_and(|charge|charge<0.2)) || (raised && !long_range_left);
            // A directed order skips the world's worth gate. Do not spend one on a solution below the energy floor.
            let null_shot=b.beam_solutions.get(&c.id).is_some_and(|solution|
                solution.expected_j<crate::params::SHIP_BEAM_MIN_EXPECTED_J.value);
            if b.ship_class!=Some(crate::world::ShipClass::Picket) {
                if screen_up {
                    if b.beam_auto || b.beam_target.is_some() {out.push(Command::EngageBeam {body:b.id,target:None});}
                } else if screen_down && null_shot {
                    if b.beam_target.is_some() {out.push(Command::EngageBeam {body:b.id,target:None});}
                    if !b.beam_auto {out.push(Command::ArmBeams {body:b.id});}
                } else if screen_down {
                    if b.beam_auto || b.beam_target!=Some(c.id) {out.push(Command::EngageBeam {body:b.id,target:Some(c.id)});}
                } else if !b.beam_auto {out.push(Command::ArmBeams {body:b.id});}
            }
            // Screen policy belongs to the platform's On/Off/Auto controller.
            if range <= Payload::Nuclear.engagement_range() && view.time >= *self.salvo_at.get(&b.id).unwrap_or(&0.0) {
                let close=range<0.1*AU;
                let conserve=escort_known && view.objective.as_ref().is_some_and(|o|o.attacker==b.faction)
                    && !close;
                let reserve=if close {0} else {LONG_RANGE_RESERVE};
                for payload in [Payload::Nuclear, Payload::Kinetic] {
                    let bank=payload.index();
                    // Reconsider the target and range at each reload. Do not
                    // commit a whole magazine on the first favourable frame.
                    if range>payload.engagement_range() || b.missile_queued[bank]>0 || view.time<b.missile_ready_at[bank] {continue;}
                    let eta=crate::world::weapon_probability::flight_seconds(payload,range,0.0);
                    let sigma=(tr.cov[0][0]+tr.cov[1][1]+(tr.velocity_sigma*eta).powi(2)).max(0.0).sqrt();
                    let confidence=crate::world::weapon_probability::supported_hit_chance(payload,range,
                        crate::world::weapon_probability::quality(c.detection),sigma,
                        crate::world::weapon_probability::evasion_score(tr.accel,tr.vel-b.vel,tr.pos-b.pos),1.0,c.active_fire_control);
                    if confidence<0.5 || c.detection<crate::sensors::DetectionLevel::Resolved {
                        if !running && range<crate::units::AU && view.time>=*self.ping_at.get(&b.id).unwrap_or(&0.0) {
                            out.push(Command::Ping {body:b.id});
                            self.ping_at.insert(b.id,view.time+BOT_PING_S.value);
                        }
                        continue;
                    }
                    let volley=b.ship_class.unwrap_or(ShipClass::Frigate).launchers(payload);
                    if b.magazine[bank]>0 && volley>0 && (close || b.magazine[bank]>=reserve+volley) {
                        out.push(Command::Launch { body: b.id, target: c.id, payload });
                        if !close {break;}
                    }
                }
                self.salvo_at.insert(b.id, view.time+if close {1.0} else {BOT_SALVO_S.value*if conserve {3.0} else {1.0}});
            }
            push_heat(&mut out,b,view,false);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::units::LIGHT_SECOND;
    use crate::world::BodyId;
    use super::*;
    use crate::session::{LocalSession,Role,ContactView,TrackView};
    use crate::mind::{ContactId,Source};
    use crate::kinematics::Vec2;

    fn encounter_view()->View {
        let session=LocalSession::new(crate::scenario::transport_intercept());
        let mut view=session.view(Role::Faction(crate::scenario::RAIDER));
        view.objective.as_mut().unwrap().sensor_site=None;
        view.objective.as_mut().unwrap().center=Vec2::new(10.0*AU,0.0);
        let ship=view.bodies.iter_mut().find(|b|b.controllable).unwrap();
        ship.pos=Vec2::ZERO;ship.vel=Vec2::ZERO;
        view.contacts=(1..=2).map(|id|ContactView {decoy:false,identified_name:None,display_class:None,detection:crate::sensors::DetectionLevel::Resolved,
            ping_remaining:0.0,active_fire_control:0.0,reporting_sensor:None,
            resolved_class:Some(if id==1 {ShipClass::Transport} else {ShipClass::Frigate}),
            resolved_interceptor:false,damage:None,id:ContactId(id),resolved_kind:Some(BodyKind::Ship),
            resolved_missile:false,quality:"resolved",stale:false,
            track:Some(TrackView {velocity_sigma:0.0,pos:Vec2::new(if id==1 {4.0*AU} else {2.0*AU},0.0),
                vel:Vec2::ZERO,accel:Vec2::ZERO,cov:[[0.0;2];2],updated_at:0.0,updates:4}),
            bearings:vec![],last_emitted_at:0.0,last_received_at:0.0,last_source:Source::Echo,
            last_snr:1e6,last_range:None}).collect();
        view
    }

    #[test]
    fn raider_retargets_blocking_escort_then_returns_to_clear_transport_route() {
        let mut view=encounter_view();
        let mut ai=Doctrine::default();
        let nuclear=crate::autopilot::weapon_standoff(Payload::Nuclear);
        assert!(ai.orders(&view).iter().any(|c|matches!(c,Command::KeepRange {target:InterceptTarget::Contact(ContactId(2)),range,..} if (*range-nuclear).abs()<1.0)));
        view.contacts[1].track.as_mut().unwrap().pos=Vec2::new(0.0,4.0*AU);
        assert!(ai.orders(&view).iter().any(|c|matches!(c,Command::Flyby {target:InterceptTarget::Contact(ContactId(1)),..})));
        view.contacts[1].track.as_mut().unwrap().pos=Vec2::new(2.0*AU,0.0);
        assert!(ai.orders(&view).iter().any(|c|matches!(c,Command::KeepRange {target:InterceptTarget::Contact(ContactId(2)),..})));
        view.contacts[1].stale=true;
        assert!(ai.orders(&view).iter().any(|c|matches!(c,Command::Flyby {target:InterceptTarget::Contact(ContactId(1)),..})));
    }

    #[test]
    fn a_clear_run_at_the_prize_turns_into_a_stop_before_the_envelope() {
        let mut view=encounter_view();
        view.contacts[1].track.as_mut().unwrap().pos=Vec2::new(0.0,4.0*AU);
        let nuclear=crate::autopilot::weapon_standoff(Payload::Nuclear);
        let braking=|orders:&[Command]|orders.iter().any(|c|matches!(c,Command::KeepRange {target:InterceptTarget::Contact(ContactId(1)),range,..} if (*range-nuclear).abs()<1.0));
        let passing=|orders:&[Command]|orders.iter().any(|c|matches!(c,Command::Flyby {target:InterceptTarget::Contact(ContactId(1)),..}));
        let mut ai=Doctrine::default();
        assert!(passing(&ai.orders(&view)),"from rest the run is flat out");
        // 20,000 km/s needs about 1.5 AU to shed at a destroyer's sustained thrust. Four AU out is early.
        let set_speed=|view:&mut View,speed:f64|view.bodies.iter_mut().find(|b|b.controllable).unwrap().vel=Vec2::new(speed,0.0);
        set_speed(&mut view,20_000.0);
        assert!(passing(&ai.orders(&view)));
        view.contacts[0].track.as_mut().unwrap().pos=Vec2::new(1.8*AU,0.0);
        assert!(passing(&Doctrine::legacy().orders(&view)),"the previous doctrine flies through");
        let orders=ai.orders(&view);
        assert!(braking(&orders) && !passing(&orders),"{orders:?}");
        // Once committed it stays committed: the stopping distance shrinks with the speed it sheds.
        set_speed(&mut view,2_000.0);
        let orders=ai.orders(&view);
        assert!(braking(&orders) && !passing(&orders),"{orders:?}");
        // A prize braking for its exit lengthens the stop, so the run-in starts earlier.
        let mut early=encounter_view();
        early.contacts[1].track.as_mut().unwrap().pos=Vec2::new(0.0,4.0*AU);
        set_speed(&mut early,20_000.0);
        early.contacts[0].track.as_mut().unwrap().pos=Vec2::new(2.6*AU,0.0);
        assert!(passing(&Doctrine::default().orders(&early)));
        early.contacts[0].track.as_mut().unwrap().accel=Vec2::new(-30.0*G0,0.0);
        early.contacts[0].track.as_mut().unwrap().vel=Vec2::new(5_000.0,0.0);
        assert!(passing(&Doctrine::default().orders(&early)),"15,000 km/s of closure still fits a full-drive stop");
        set_speed(&mut early,25_000.0);
        assert!(braking(&Doctrine::default().orders(&early)));
        early.contacts[0].track.as_mut().unwrap().accel=Vec2::ZERO;
        assert!(passing(&Doctrine::default().orders(&early)),"the same closure on a coasting prize is not yet due");
        // Opening range is not a run-in.
        set_speed(&mut early,-20_000.0);
        assert!(passing(&Doctrine::default().orders(&early)));
    }

    #[test]
    fn beams_go_for_the_drive_of_a_faster_ship_and_the_hull_of_anything_else() {
        use crate::world::weapon_fit::BeamAim;
        let mut view=encounter_view();
        let own=view.bodies.iter().find(|b|b.controllable).unwrap().ship_class.unwrap();
        let aims=|orders:&[Command]|orders.iter().filter_map(|c|match c {Command::SetBeamAim {aim,..}=>Some(*aim),_=>None}).collect::<Vec<_>>();
        let faster=ShipClass::COMBAT.into_iter().find(|c|c.max_g()>own.max_g()).expect("a faster class exists");
        let slower=ShipClass::COMBAT.into_iter().find(|c|c.max_g()<=own.max_g()).unwrap();
        view.contacts[1].resolved_class=Some(faster);
        assert_eq!(aims(&Doctrine::default().orders(&view)),vec![BeamAim::Drive]);
        assert!(aims(&Doctrine::legacy().orders(&view)).is_empty(),"the previous doctrine never lays its beam");
        view.bodies.iter_mut().find(|b|b.controllable).unwrap().beam_aim=BeamAim::Drive;
        assert!(aims(&Doctrine::default().orders(&view)).is_empty(),"an aim already held is not ordered again");
        view.contacts[1].resolved_class=Some(slower);
        assert_eq!(aims(&Doctrine::default().orders(&view)),vec![BeamAim::Hull]);
    }

    #[test]
    fn a_quarry_going_dark_leaves_a_decoy_to_carry_its_burn() {
        let session=LocalSession::new(crate::scenario::Scenario::HideAndSeek.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::RAIDER));
        let hunt=view.objective.as_ref().unwrap().center;
        let deadline=view.objective.as_ref().unwrap().escape_by.unwrap();
        let quarry=view.bodies.iter_mut().find(|b|b.controllable).unwrap();
        assert!(quarry.decoys>0,"combatants carry decoys");
        let direction=(hunt-quarry.pos).normalized();
        quarry.vel=direction*((hunt-quarry.pos).length()/(deadline*0.5));
        quarry.thrust=direction*120.0*G0;
        let orders=Doctrine::default().orders(&view);
        let decoy=orders.iter().position(|c|matches!(c,Command::DeployDecoy {..})).expect("a decoy is released");
        let coast=orders.iter().position(|c|matches!(c,Command::Coast {..})).unwrap();
        assert!(decoy<coast,"the decoy leaves while the drive is still lit");
        assert!(orders[coast + 1..].iter().any(|c|matches!(c, Command::Emcon { silent: true, .. })));
        assert!(!Doctrine::legacy().orders(&view).iter().any(|c|matches!(c,Command::DeployDecoy {..})));
        let quarry=view.bodies.iter_mut().find(|b|b.controllable).unwrap();
        quarry.decoys=0;
        assert!(!Doctrine::default().orders(&view).iter().any(|c|matches!(c,Command::DeployDecoy {..})));
    }

    #[test]
    fn crossing_escort_motion_blocks_an_otherwise_clear_route() {
        let mut view=encounter_view();
        let eta=(2.0*4.0*AU/(SHIP_MAX_ACCEL_G.value*G0)).sqrt();
        let escort=view.contacts[1].track.as_mut().unwrap();
        escort.pos=Vec2::new(AU,4.0*AU);
        escort.vel=Vec2::new(0.0,-8.0*AU/eta);
        let ship=view.bodies.iter().find(|b|b.controllable).unwrap();
        assert_eq!(choose_target(&view,ship,None).0.unwrap().id,ContactId(2));
    }

    #[test]
    fn known_active_station_changes_approach_but_does_not_prevent_self_defence() {
        let mut view=encounter_view();
        view.contacts[1].track.as_mut().unwrap().pos=Vec2::new(0.0,4.0*AU);
        view.objective.as_mut().unwrap().sensor_site=Some(crate::world::SensorSite {
            pos:Vec2::new(3.0*AU,0.0),sensors:crate::sensors::SensorSuite::FULL});
        let mut ai=Doctrine::default();
        let cautious=ai.orders(&view);
        assert!(cautious.iter().any(|c|matches!(c,Command::Flyby {..})));
        assert!(!cautious.iter().any(|c|matches!(c,Command::Ping {..}|Command::Launch {..})));
        view.contacts[1].track.as_mut().unwrap().pos=Vec2::new(0.1*AU,0.0);
        let kinetic=crate::autopilot::weapon_standoff(Payload::Kinetic);
        assert!(ai.orders(&view).iter().any(|c|matches!(c,Command::KeepRange {target:InterceptTarget::Contact(ContactId(2)),range,..} if (*range-kinetic).abs()<1.0)));
        let ship=view.bodies.iter().find(|b|b.controllable).unwrap();
        let mut site=view.objective.as_ref().unwrap().sensor_site.clone().unwrap();
        site.sensors.passive=false;site.sensors.active=false;
        assert!(station_detour(ship,&site,site.pos).is_none());
        site.sensors.active=true;
        assert!(station_detour(ship,&site,site.pos).is_some());
    }

    #[test]
    fn no_track_raider_heads_for_the_known_exit() {
        let mut view=encounter_view();
        view.contacts.clear();
        let exit=view.objective.as_ref().unwrap().center;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::MoveTo {point,..} if *point==exit)));
        assert!(!orders.iter().any(|c|matches!(c,Command::Ping {..})));
    }

    #[test]
    fn known_escort_reduces_salvos_and_preserves_close_range_reserve() {
        let session=LocalSession::new(crate::scenario::transport_intercept());
        let mut view=session.view(Role::Faction(crate::scenario::RAIDER));
        view.objective.as_mut().unwrap().sensor_site=None;
        let ship=view.bodies.iter().find(|b|b.controllable).unwrap().clone();
        view.contacts=(1..=2).map(|id|ContactView {decoy:false,identified_name:None,display_class:None,detection:crate::sensors::DetectionLevel::Resolved,ping_remaining:0.0,active_fire_control:0.0,reporting_sensor:None,resolved_class:None,
            resolved_interceptor:false,
            damage:None,
            id:ContactId(id),resolved_kind:Some(BodyKind::Ship),resolved_missile:false,
            quality:"position resolution",stale:false,
            track:Some(TrackView {velocity_sigma:1.0,pos:ship.pos+Vec2::new(0.1*AU,id as f64),vel:Vec2::ZERO,accel:Vec2::ZERO,
                cov:[[1.0,0.0],[0.0,1.0]],updated_at:0.0,updates:4}),
            bearings:vec![],last_emitted_at:0.0,last_received_at:0.0,last_source:Source::Echo,last_snr:1e6,last_range:Some(0.1*AU),
        }).collect();
        let launches=|orders:Vec<Command>|orders.into_iter().filter(|c|matches!(c,Command::Launch {..})).count();
        let mut ai=Doctrine::default();
        assert_eq!(launches(ai.orders(&view)),1);
        view.time=BOT_SALVO_S.value;
        assert_eq!(launches(ai.orders(&view)),0,"longer pause between salvos");
        view.time=3.0*BOT_SALVO_S.value;
        view.bodies.iter_mut().find(|b|b.id==ship.id).unwrap().magazine=[4; 2];
        assert_eq!(launches(ai.orders(&view)),0,"four rounds of each type held back");
        view.time=6.0*BOT_SALVO_S.value;
        for c in &mut view.contacts {c.track.as_mut().unwrap().pos=ship.pos+Vec2::new(4.0*LIGHT_SECOND,0.0);}
        assert_eq!(launches(ai.orders(&view)),2,"at most one order per ready bank");
        view.time+=10.0;
        view.bodies.iter_mut().find(|b|b.id==ship.id).unwrap().missile_ready_at=[view.time+20.,view.time+50.];
        assert_eq!(launches(ai.orders(&view)),0,"wait for the next decision at reload");
        view.bodies.iter_mut().find(|b|b.id==ship.id).unwrap().missile_ready_at=[0.;2];
        view.time+=10.0;
        view.bodies.iter_mut().find(|b|b.id==ship.id).unwrap().missile_queued=[4; 2];
        assert_eq!(launches(ai.orders(&view)),0,"already queued rounds are not queued twice");
        view.time+=10.0;
        for c in &mut view.contacts {c.track.as_mut().unwrap().pos=ship.pos+Vec2::new(3.0*AU,0.0);}
        assert_eq!(launches(ai.orders(&view)),0,"no routine long-range expenditure");
    }

    fn resolved_ship(id:u32,pos:Vec2)->ContactView {
        ContactView {decoy:false,identified_name:None,display_class:None,detection:crate::sensors::DetectionLevel::Resolved,
            ping_remaining:0.0,active_fire_control:0.0,reporting_sensor:None,resolved_class:Some(ShipClass::Cruiser),
            resolved_interceptor:false,damage:None,id:ContactId(id),resolved_kind:Some(BodyKind::Ship),
            resolved_missile:false,quality:"resolved",stale:false,
            track:Some(TrackView {velocity_sigma:10.0,pos,vel:Vec2::ZERO,accel:Vec2::ZERO,
                cov:[[1.0e16,0.0],[0.0,1.0e16]],updated_at:0.0,updates:4}),
            bearings:vec![],last_emitted_at:0.0,last_received_at:0.0,last_source:Source::Echo,
            last_snr:1e6,last_range:None}
    }

    fn own_ships(view:&mut View) {
        for b in &mut view.bodies {
            if b.kind==BodyKind::Ship && b.armed {b.controllable=true;}
        }
    }

    #[test]
    fn raid_screen_holds_the_station_until_a_ship_reaches_it() {
        let session=LocalSession::new(crate::scenario::Scenario::Raid.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::RAIDER));
        own_ships(&mut view);
        let station=view.bodies.iter().find(|b|b.kind==BodyKind::Station).unwrap().pos;
        view.contacts=vec![resolved_ship(1,station+Vec2::new(4.0*AU,0.0))];
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().all(|c|!matches!(c,Command::KeepRange {..}|Command::Flyby {..}|Command::MoveTo {..}|Command::Evade {..})));
        for ship in view.bodies.iter().filter(|b|b.controllable) {
            let already=matches!(ship.autopilot.map(|ap|ap.order),Some(crate::world::Order::Follow {target:crate::world::BodyId(1),..}));
            let ordered=orders.iter().any(|c|matches!(c,Command::Follow {body,target:crate::world::BodyId(1),..} if *body==ship.id));
            assert!(already||ordered,"{ship:?} left the screen\n{orders:?}");
        }
        view.contacts[0].track.as_mut().unwrap().pos=station+Vec2::new(0.2*AU,0.0);
        let orders=Doctrine::default().orders(&view);
        for ship in view.bodies.iter().filter(|b|b.controllable) {
            assert!(orders.iter().any(|c|matches!(c,Command::KeepRange {body,..} if *body==ship.id)),"{:?} did not fight",ship.id);
        }
        assert!(orders.iter().all(|c|!matches!(c,Command::Follow {..}|Command::MoveTo {..})));
    }

    #[test]
    fn quarry_stays_dark_until_the_hunter_is_close() {
        let session=LocalSession::new(crate::scenario::Scenario::HideAndSeek.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::RAIDER));
        let dark=|orders:&[Command]| !orders.iter().any(|c|matches!(c,Command::Ping {..}|Command::SetSystemMode {..}|Command::SetScreen {..}));
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::SetThrust {thrust,..} if thrust.length()>100.0*G0)),"{orders:?}");
        assert!(dark(&orders));
        assert!(!orders.iter().any(|c|matches!(c,Command::KeepRange {..}|Command::Flyby {..}|Command::Evade {..})));
        let quarry=view.bodies.iter().find(|b|b.controllable).unwrap().pos;
        view.contacts=vec![resolved_ship(1,quarry+Vec2::new(1.5*AU,0.0))];
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::SetThrust {..})),"{orders:?}");
        assert!(dark(&orders));
        assert!(!orders.iter().any(|c|matches!(c,Command::KeepRange {..}|Command::Flyby {..}|Command::Evade {..}|Command::MoveTo {..}|Command::Launch {..}|Command::ArmBeams {..}|Command::EngageBeam {..})));
        view.contacts[0].track.as_mut().unwrap().pos=quarry+Vec2::new(0.05*AU,0.0);
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::KeepRange {..})));
        assert!(dark(&orders));
        assert!(!orders.iter().any(|c|matches!(c,Command::Evade {..}|Command::Ping {..})));
    }

    #[test]
    fn hunter_searches_the_ground_and_runs_down_a_track() {
        let session=LocalSession::new(crate::scenario::Scenario::HideAndSeek.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::ESCORT));
        own_ships(&mut view);
        let ground=view.objective.as_ref().unwrap().center;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::MoveTo {point,..} if (*point-ground).length()<1.0)),"{orders:?}");
        assert!(!orders.iter().any(|c|matches!(c,Command::KeepRange {..}|Command::Flyby {..}|Command::Evade {..})));
        let hunter=view.bodies.iter().find(|b|b.controllable).unwrap().pos;
        let contact=hunter+Vec2::new(1.5*AU,0.0);
        view.contacts=vec![resolved_ship(1,contact)];
        let radius=view.objective.as_ref().unwrap().radius;
        let from=contact-ground;
        let gate=ground+from.normalized()*(radius+EVADE_CATCH);
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::MoveTo {point,..} if (*point-gate).length()<1.0)),"{orders:?}");
        assert!(!orders.iter().any(|c|matches!(c,Command::KeepRange {..}|Command::Flyby {..}|Command::Evade {..}|Command::Launch {..}|Command::ArmBeams {..}|Command::EngageBeam {..})));
        view.contacts[0].track.as_mut().unwrap().pos=hunter+Vec2::new(0.05*AU,0.0);
        let orders=Doctrine::default().orders(&view);
        let kinetic=crate::autopilot::weapon_standoff(Payload::Kinetic);
        assert!(orders.iter().any(|c|matches!(c,Command::KeepRange {range,..} if (*range-kinetic).abs()<1.0)),"{orders:?}");
    }

    #[test]
    fn long_range_standoff_ends_when_only_the_reserve_remains() {
        let mut view=encounter_view();
        let nuclear=crate::autopilot::weapon_standoff(Payload::Nuclear);
        let kinetic=crate::autopilot::weapon_standoff(Payload::Kinetic);
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::KeepRange {range,..} if (*range-nuclear).abs()<1.0)),"{orders:?}");
        view.bodies.iter_mut().find(|b|b.controllable).unwrap().magazine[Payload::Nuclear.index()]=LONG_RANGE_RESERVE;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::KeepRange {range,..} if (*range-kinetic).abs()<1.0)),"{orders:?}");
    }

    #[test]
    fn quarry_burns_until_its_speed_can_beat_the_clock() {
        let session=LocalSession::new(crate::scenario::Scenario::HideAndSeek.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::RAIDER));
        let hunt=view.objective.as_ref().unwrap().center;
        let deadline=view.objective.as_ref().unwrap().escape_by.expect("the hunt is on a clock");
        let quarry=view.bodies.iter_mut().find(|b|b.controllable).unwrap();
        let direction=(hunt-quarry.pos).normalized();
        let distance=(hunt-quarry.pos).length();
        quarry.vel=direction*9.0;
        quarry.thrust=direction*120.0*G0;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::SetThrust {..})),"{orders:?}");
        assert!(!orders.iter().any(|c|matches!(c,Command::Coast {..}|Command::MoveTo {..})));
        assert!(9.0*deadline<distance,"a 9 km/s coast must miss the hunting ground");
        let quarry=view.bodies.iter_mut().find(|b|b.controllable).unwrap();
        quarry.vel=direction*(distance/(deadline*0.5));
        quarry.thrust=direction*120.0*G0;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::Coast {..})));
        assert!(!orders.iter().any(|c|matches!(c,Command::SetThrust {..}|Command::MoveTo {..})));
    }

    #[test]
    fn a_battle_fights_the_nearest_warship_not_the_track_nearest_the_enemy_start() {
        let session=LocalSession::new(crate::scenario::Scenario::Armada.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::ESCORT));
        own_ships(&mut view);
        let ship=view.bodies.iter().find(|b|b.id==BodyId(0)).unwrap().pos;
        let center=view.objective.as_ref().unwrap().center;
        let axis=(center-ship).normalized();
        let side=Vec2::new(-axis.y,axis.x);
        let mut near=resolved_ship(1,ship+side*(3.0*AU));
        near.resolved_class=None;
        let mut far=resolved_ship(2,center-axis*(0.3*AU));
        far.resolved_class=None;
        view.contacts=vec![near,far];
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::KeepRange {body:BodyId(0),target:InterceptTarget::Contact(ContactId(1)),..})),"{orders:?}");
        assert!(orders.iter().all(|c|!matches!(c,Command::Flyby {body:BodyId(0),..}|Command::KeepRange {body:BodyId(0),target:InterceptTarget::Contact(ContactId(2)),..})));
    }

    #[test]
    fn a_capital_holds_the_slow_ship_until_something_reaches_nuclear_range() {
        let session=LocalSession::new(crate::scenario::Scenario::Armada.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::ESCORT));
        own_ships(&mut view);
        let ship=view.bodies.iter().find(|b|b.id==BodyId(0)).unwrap().pos;
        let axis=(view.objective.as_ref().unwrap().center-ship).normalized();
        let mut picket=resolved_ship(1,ship+axis*(6.0*AU));
        picket.resolved_class=None;
        picket.track.as_mut().unwrap().vel=-axis*20_000.0;
        let mut capital=resolved_ship(2,ship+axis*(6.4*AU));
        capital.resolved_class=None;
        capital.track.as_mut().unwrap().vel=-axis*4_000.0;
        let mut trailer=resolved_ship(3,ship+axis*(12.0*AU));
        trailer.resolved_class=None;
        trailer.track.as_mut().unwrap().vel=Vec2::ZERO;
        view.contacts=vec![picket,capital,trailer];
        let bb=view.bodies.iter().find(|b|b.id==BodyId(0)).unwrap();
        assert_eq!(choose_target(&view,bb,None).0.unwrap().id,ContactId(2));
        assert_eq!(choose_target(&view,bb,Some(ContactId(1))).0.unwrap().id,ContactId(2));
        assert_eq!(choose_target(&view,bb,Some(ContactId(2))).0.unwrap().id,ContactId(2));
        view.contacts[0].track.as_mut().unwrap().pos=ship+axis*(0.8*AU);
        assert_eq!(choose_target(&view,bb,Some(ContactId(2))).0.unwrap().id,ContactId(1));
        view.contacts[0].track.as_mut().unwrap().pos=ship+axis*(6.0*AU);
        let dd=view.bodies.iter().find(|b|b.id==BodyId(2)).unwrap();
        assert_eq!(dd.ship_class,Some(ShipClass::Destroyer));
        assert_eq!(choose_target(&view,dd,None).0.unwrap().id,ContactId(2));
        let picket=view.bodies.iter().find(|b|b.id==BodyId(7)).unwrap();
        assert_eq!(picket.ship_class,Some(ShipClass::Picket));
        assert_eq!(choose_target(&view,picket,None).0.unwrap().id,ContactId(2));
        let mut raiders=session.view(Role::Faction(crate::scenario::RAIDER));
        own_ships(&mut raiders);
        let flag_pos=raiders.bodies.iter().find(|b|b.id==BodyId(10)).unwrap().pos;
        let toward=(view.bodies.iter().find(|b|b.id==BodyId(0)).unwrap().pos-flag_pos).normalized();
        let mut fast=resolved_ship(4,flag_pos+toward*(6.0*AU));
        fast.resolved_class=None;
        fast.track.as_mut().unwrap().vel=-toward*18_000.0;
        let mut slow=resolved_ship(5,flag_pos+toward*(6.5*AU));
        slow.resolved_class=None;
        slow.track.as_mut().unwrap().vel=-toward*3_000.0;
        raiders.contacts=vec![fast,slow];
        let flag=raiders.bodies.iter().find(|b|b.id==BodyId(10)).unwrap();
        let (chosen,engage)=choose_target(&raiders,flag,None);
        assert_eq!(chosen.unwrap().id,ContactId(5));
        assert!(!engage);
    }

    #[test]
    fn armada_attackers_close_and_defenders_are_not_sent_home() {
        let session=LocalSession::new(crate::scenario::Scenario::Armada.build(42,crate::scenario::home_system()));
        let center=session.view(Role::Spectator).objective.unwrap().center;
        let mut defenders=session.view(Role::Faction(crate::scenario::RAIDER));
        own_ships(&mut defenders);
        let orders=Doctrine::default().orders(&defenders);
        assert!(orders.iter().all(|c|!matches!(c,Command::MoveTo {point,..} if (*point-center).length()<AU)),"{orders:?}");
        let mut attackers=session.view(Role::Faction(crate::scenario::ESCORT));
        attackers.contacts.clear();
        let player=attackers.objective.as_ref().unwrap().player;
        for b in &mut attackers.bodies {b.controllable=b.kind==BodyKind::Ship && b.armed && Some(b.id)!=player;}
        let orders=Doctrine::default().orders(&attackers);
        let closing=orders.iter().filter(|c|matches!(c,Command::MoveTo {point,..} if (*point-center).length()<1.0)).count();
        assert_eq!(closing,9,"allies without a track head for the enemy fleet");
    }

    #[test]
    fn raid_attacker_fires_on_an_unguarded_station() {
        let session=LocalSession::new(crate::scenario::Scenario::Raid.build(42,crate::scenario::home_system()));
        let mut view=session.view(Role::Faction(crate::scenario::ESCORT));
        let cruiser=view.bodies.iter().find(|b|b.controllable).unwrap().id;
        let origin=view.bodies.iter().find(|b|b.id==cruiser).unwrap().pos;
        let station_at=origin+Vec2::new(2.0*AU,0.0);
        let mut station=resolved_ship(1,station_at);
        station.resolved_kind=Some(BodyKind::Station);
        station.resolved_class=None;
        let mut probe=resolved_ship(3,origin+Vec2::new(LIGHT_SECOND,0.0));
        probe.resolved_kind=Some(BodyKind::Probe);
        probe.resolved_class=None;
        view.contacts=vec![station.clone(),probe.clone()];
        let orders=Doctrine::default().orders(&view);
        let aimed=|orders:&[Command],id:u32| orders.iter().any(|c|matches!(c,
            Command::KeepRange {body,target:InterceptTarget::Contact(ContactId(n)),..}
            | Command::Flyby {body,target:InterceptTarget::Contact(ContactId(n)),..}
            if *body==cruiser && *n==id));
        assert!(aimed(&orders,1),"{orders:?}");
        assert!(!aimed(&orders,3),"{orders:?}");
        assert!(orders.iter().any(|c|matches!(c,Command::KeepRange {target:InterceptTarget::Contact(ContactId(1)),..})));
        assert!(!orders.iter().any(|c|matches!(c,Command::Flyby {target:InterceptTarget::Contact(ContactId(1)),..})));
        view.contacts=vec![station,resolved_ship(2,station_at+Vec2::new(0.2*AU,0.0)),probe];
        let orders=Doctrine::default().orders(&view);
        assert!(aimed(&orders,2),"{orders:?}");
        assert!(!aimed(&orders,1) && !aimed(&orders,3),"{orders:?}");

        let mut defenders=session.view(Role::Faction(crate::scenario::RAIDER));
        own_ships(&mut defenders);
        let mut station=resolved_ship(9,defenders.objective.as_ref().unwrap().center);
        station.resolved_kind=Some(BodyKind::Station);
        station.resolved_class=None;
        defenders.contacts=vec![station];
        let orders=Doctrine::default().orders(&defenders);
        assert!(orders.iter().all(|c|!matches!(c,Command::KeepRange {..}|Command::Flyby {..}|Command::Evade {..})));
        for ship in defenders.bodies.iter().filter(|b|b.controllable) {
            let already=matches!(ship.autopilot.map(|ap|ap.order),Some(crate::world::Order::Follow {target:crate::world::BodyId(1),..}));
            let ordered=orders.iter().any(|c|matches!(c,Command::Follow {body,target:crate::world::BodyId(1),..} if *body==ship.id));
            assert!(already||ordered,"{ship:?} left the screen\n{orders:?}");
        }
    }

    #[test]
    fn beam_holds_until_the_received_screen_drops() {
        use crate::damage::{Damage,Report,System};
        let mut view=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Destroyer)).view(Role::Faction(crate::scenario::RAIDER));
        view.objective.as_mut().unwrap().sensor_site=None;
        let ship=view.bodies.iter().find(|b|b.controllable).unwrap().id;
        let origin=view.bodies.iter().find(|b|b.id==ship).unwrap().pos;
        let mut contact=resolved_ship(7,origin+Vec2::new(4.0*LIGHT_SECOND,0.0));
        contact.damage=Some(Report {damage:Damage::default(),installed:[true;System::COUNT],observed_at:0.0,screen_available:1.0,heat_fraction:0.0});
        view.contacts=vec![contact];
        let body=view.bodies.iter_mut().find(|b|b.id==ship).unwrap();
        body.beam_auto=true;
        body.beam_target=None;
        #[derive(Clone,Copy,Debug,PartialEq)]
        enum Beam {Hold,Fire(ContactId),Arm}
        let beam=|orders:&[Command]| -> Vec<Beam> {
            orders.iter().filter_map(|c|match c {
                Command::EngageBeam {body,target:None} if *body==ship => Some(Beam::Hold),
                Command::EngageBeam {body,target:Some(id)} if *body==ship => Some(Beam::Fire(*id)),
                Command::ArmBeams {body} if *body==ship => Some(Beam::Arm),
                _=>None,
            }).collect()
        };
        let orders=Doctrine::default().orders(&view);
        assert_eq!(beam(&orders),vec![Beam::Hold],"a raised screen is held, not fired into: {orders:?}");
        view.bodies.iter_mut().find(|b|b.id==ship).unwrap().beam_auto=false;
        let orders=Doctrine::default().orders(&view);
        assert!(beam(&orders).is_empty(),"a beam already held is not ordered again: {orders:?}");
        view.contacts[0].damage.as_mut().unwrap().screen_available=0.1;
        let orders=Doctrine::default().orders(&view);
        assert_eq!(beam(&orders),vec![Beam::Fire(ContactId(7))],"{orders:?}");
        view.bodies.iter_mut().find(|b|b.id==ship).unwrap().beam_target=Some(ContactId(7));
        let orders=Doctrine::default().orders(&view);
        assert!(beam(&orders).is_empty(),"the same target is not reissued: {orders:?}");
        let body=view.bodies.iter_mut().find(|b|b.id==ship).unwrap();
        body.beam_auto=false;
        body.beam_target=None;
        view.contacts[0].damage.as_mut().unwrap().screen_available=0.35;
        let orders=Doctrine::default().orders(&view);
        assert_eq!(beam(&orders),vec![Beam::Arm],"the band between 0.2 and 0.5 still arms: {orders:?}");
        view.contacts[0].track.as_mut().unwrap().pos=origin+Vec2::new(AU,0.0);
        view.contacts[0].damage.as_mut().unwrap().screen_available=1.0;
        let orders=Doctrine::default().orders(&view);
        assert_eq!(beam(&orders),vec![Beam::Arm],"outside ten light-seconds a full screen is not a hold: {orders:?}");
        view.contacts[0].track.as_mut().unwrap().pos=origin+Vec2::new(4.0*LIGHT_SECOND,0.0);
        view.contacts[0].damage=None;
        let orders=Doctrine::default().orders(&view);
        assert_eq!(beam(&orders),vec![Beam::Arm],"an unknown screen still arms: {orders:?}");

        let mut picket=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Picket)).view(Role::Faction(crate::scenario::RAIDER));
        picket.objective.as_mut().unwrap().sensor_site=None;
        let ship=picket.bodies.iter().find(|b|b.controllable).unwrap().id;
        let origin=picket.bodies.iter().find(|b|b.id==ship).unwrap().pos;
        let mut contact=resolved_ship(7,origin+Vec2::new(4.0*LIGHT_SECOND,0.0));
        contact.damage=Some(Report {damage:Damage::default(),installed:[true;System::COUNT],observed_at:0.0,screen_available:0.1,heat_fraction:0.0});
        picket.contacts=vec![contact];
        picket.bodies.iter_mut().find(|b|b.id==ship).unwrap().beam_auto=false;
        let orders=Doctrine::default().orders(&picket);
        assert!(orders.iter().all(|c|!matches!(c,Command::EngageBeam {..}|Command::ArmBeams {..})),"{orders:?}");
    }

    #[test]
    fn an_empty_magazine_fires_into_a_raised_screen() {
        use crate::damage::{Damage,Report,System};
        let mut view=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Destroyer)).view(Role::Faction(crate::scenario::RAIDER));
        view.objective.as_mut().unwrap().sensor_site=None;
        let ship=view.bodies.iter().find(|b|b.controllable).unwrap().id;
        let origin=view.bodies.iter().find(|b|b.id==ship).unwrap().pos;
        let mut contact=resolved_ship(7,origin+Vec2::new(4.0*LIGHT_SECOND,0.0));
        contact.damage=Some(Report {damage:Damage::default(),installed:[true;System::COUNT],observed_at:0.0,screen_available:1.0,heat_fraction:0.0});
        view.contacts=vec![contact];
        let body=view.bodies.iter_mut().find(|b|b.id==ship).unwrap();
        body.magazine=[0,0];
        body.missile_queued=[0,0];
        body.beam_auto=false;
        body.beam_target=None;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::EngageBeam {body,target:Some(ContactId(7))} if *body==ship)),"{orders:?}");
        assert!(!orders.iter().any(|c|matches!(c,Command::EngageBeam {target:None,..})));
    }

    #[test]
    fn srms_do_not_hold_the_beam_against_a_raised_screen() {
        use crate::damage::{Damage,Report,System};
        let mut view=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Destroyer)).view(Role::Faction(crate::scenario::RAIDER));
        view.objective.as_mut().unwrap().sensor_site=None;
        let ship=view.bodies.iter().find(|b|b.controllable).unwrap().id;
        let origin=view.bodies.iter().find(|b|b.id==ship).unwrap().pos;
        let mut contact=resolved_ship(7,origin+Vec2::new(4.0*LIGHT_SECOND,0.0));
        contact.damage=Some(Report {damage:Damage::default(),installed:[true;System::COUNT],observed_at:0.0,screen_available:1.0,heat_fraction:0.0});
        view.contacts=vec![contact];
        let body=view.bodies.iter_mut().find(|b|b.id==ship).unwrap();
        assert!(body.magazine[Payload::Nuclear.index()]>0,"the hold test still has long-range rounds");
        body.magazine[Payload::Nuclear.index()]=0;
        body.missile_queued=[0,0];
        body.beam_auto=true;
        body.beam_target=None;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::EngageBeam {body,target:Some(ContactId(7))} if *body==ship)),"{orders:?}");
        assert!(!orders.iter().any(|c|matches!(c,Command::EngageBeam {target:None,..})));
        let body=view.bodies.iter_mut().find(|b|b.id==ship).unwrap();
        body.magazine=[0,0];
        body.missile_queued=[0,1];
        body.beam_auto=true;
        body.beam_target=None;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::EngageBeam {body,target:None} if *body==ship)),"a queued long-range round still holds: {orders:?}");
    }

    #[test]
    fn a_null_beam_solution_is_not_assigned() {
        use crate::damage::{Damage,Report,System};
        let mut view=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Destroyer)).view(Role::Faction(crate::scenario::RAIDER));
        view.objective.as_mut().unwrap().sensor_site=None;
        let ship=view.bodies.iter().find(|b|b.controllable).unwrap().id;
        let origin=view.bodies.iter().find(|b|b.id==ship).unwrap().pos;
        let mut contact=resolved_ship(7,origin+Vec2::new(4.0*LIGHT_SECOND,0.0));
        contact.damage=Some(Report {damage:Damage::default(),installed:[true;System::COUNT],observed_at:0.0,screen_available:0.1,heat_fraction:0.0});
        view.contacts=vec![contact];
        let body=view.bodies.iter_mut().find(|b|b.id==ship).unwrap();
        body.beam_auto=false;
        body.beam_target=Some(ContactId(7));
        body.beam_solutions.insert(ContactId(7),crate::world::BeamSolution {
            range_km:4.0*LIGHT_SECOND,flight_s:4.0,aim_sigma_km:100.0,spot_km:0.1,expected_j:0.0,coupled_fraction:0.0,worth_firing:false,
        });
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::EngageBeam {body,target:None} if *body==ship)),"{orders:?}");
        assert!(orders.iter().any(|c|matches!(c,Command::ArmBeams {body} if *body==ship)),"{orders:?}");
        assert!(!orders.iter().any(|c|matches!(c,Command::EngageBeam {target:Some(_),..})),"{orders:?}");
        let body=view.bodies.iter_mut().find(|b|b.id==ship).unwrap();
        body.beam_solutions.get_mut(&ContactId(7)).unwrap().expected_j=1.0e14;
        body.beam_auto=false;
        body.beam_target=None;
        let orders=Doctrine::default().orders(&view);
        assert!(orders.iter().any(|c|matches!(c,Command::EngageBeam {body,target:Some(ContactId(7))} if *body==ship)),"{orders:?}");
    }

    #[test]
    fn a_ship_with_a_dead_drive_still_fights_inside_beam_range() {
        use crate::damage::{Condition,System};
        use crate::session::LocalSession;
        let mut close=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Frigate)).view(Role::Faction(crate::scenario::RAIDER));
        close.objective.as_mut().unwrap().sensor_site=None;
        let id=close.bodies.iter().find(|b|b.armed && b.controllable).unwrap().id;
        let pos=close.bodies.iter().find(|b|b.id==id).unwrap().pos;
        close.contacts=vec![resolved_ship(4,pos+Vec2::new(4.0*LIGHT_SECOND,0.0))];
        close.bodies.iter_mut().find(|b|b.id==id).unwrap().damage.damage.systems[System::Propulsion as usize]=Condition::Destroyed;
        let orders=Doctrine::default().orders(&close);
        assert!(orders.iter().any(|o|matches!(o,Command::KeepRange {..})));
        assert!(!orders.iter().any(|o|matches!(o,Command::Surrender {..}|Command::Withdraw {..}|Command::SetRepairGoal {goal:crate::damage::RepairGoal::Escape,..})));
        close.contacts.clear();
        assert!(Doctrine::default().orders(&close).iter().any(|o|matches!(o,Command::Surrender {..})));
        let mut stranded=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Destroyer)).view(Role::Faction(crate::scenario::RAIDER));
        stranded.contacts.clear();
        stranded.bodies.iter_mut().find(|b|b.armed && b.controllable).unwrap().damage.damage.systems[System::Propulsion as usize]=Condition::Destroyed;
        let orders=Doctrine::default().orders(&stranded);
        assert!(orders.iter().any(|o|matches!(o,Command::Withdraw {..})));
        assert!(!orders.iter().any(|o|matches!(o,Command::Surrender {..}|Command::KeepRange {..})));
    }

    fn heat_ship(view:&mut View,fraction:f64,dumping:bool)->BodyId {
        let ship=view.bodies.iter_mut().find(|b|b.controllable).unwrap();
        let scale=ship.ship_class.unwrap().scale();
        ship.thermal=crate::thermal::Thermal::at_fraction(fraction,scale);
        ship.thermal.dumping=dumping;
        ship.id
    }
    fn drive_limits(orders:&[Command],id:BodyId)->Vec<f64> {
        orders.iter().filter_map(|c|match c {Command::SetDriveLimit {body,g} if *body==id => Some(*g),_=>None}).collect()
    }
    fn radiator_commands(orders:&[Command],id:BodyId)->Vec<bool> {
        orders.iter().filter_map(|c|match c {Command::SetHeatDump {body,enabled} if *body==id => Some(*enabled),_=>None}).collect()
    }
    fn tracked(kind:Option<BodyKind>,missile:bool,stale:bool,pos:Vec2)->ContactView {
        let mut contact=resolved_ship(8,pos);
        contact.resolved_kind=kind;
        contact.resolved_missile=missile;
        contact.stale=stale;
        if missile || !matches!(kind,Some(BodyKind::Ship)) {contact.resolved_class=None;}
        contact
    }

    #[test]
    fn heat_holds_cruise_near_a_threat_and_dumps_only_when_clear() {
        let mut clear=encounter_view();
        let id=heat_ship(&mut clear,0.8,false);
        let orders=Doctrine::default().orders(&clear);
        assert_eq!(radiator_commands(&orders,id),vec![true],"a hot ship opens the radiators when nothing is inside 1.4 AU");
        assert!(drive_limits(&orders,id).is_empty(),"an open picture does not throttle the drive");
        let cruise=cruise_g(&clear.bodies.iter().find(|b|b.id==id).unwrap().thermal,clear.bodies.iter().find(|b|b.id==id).unwrap().ship_class.unwrap());
        let max_g=clear.bodies.iter().find(|b|b.id==id).unwrap().ship_class.unwrap().max_g();
        assert!(cruise>20.0+1.0 && cruise<max_g-1.0,"cruise {cruise:.2}g sits under the class maximum {max_g:.0}g");
        assert!((cruise-SHIP_MAX_ACCEL_G.value).abs()>1.0,"cruise must not be the sensor-site full-power limit");

        for (label,contact) in [
            ("ship",tracked(Some(BodyKind::Ship),false,false,Vec2::new(0.5*AU,0.0))),
            ("station",tracked(Some(BodyKind::Station),false,false,Vec2::new(0.5*AU,0.0))),
            ("missile",tracked(Some(BodyKind::Missile),true,false,Vec2::new(0.5*AU,0.0))),
            ("unidentified",tracked(None,false,false,Vec2::new(0.5*AU,0.0))),
        ] {
            let mut view=encounter_view();
            let id=heat_ship(&mut view,0.8,false);
            view.objective.as_mut().unwrap().sensor_site=Some(crate::world::SensorSite {pos:Vec2::new(40.0*AU,0.0),sensors:crate::sensors::SensorSuite::FULL});
            view.contacts=vec![contact];
            let orders=Doctrine::default().orders(&view);
            let limits=drive_limits(&orders,id);
            assert!((limits.last().copied().unwrap_or(0.0)-cruise).abs()<1e-6,"{label} in reach cruises, last limit {limits:?}");
            assert!(!radiator_commands(&orders,id).contains(&true),"{label} in reach keeps the radiators shut");
        }

        let mut closing=encounter_view();
        let id=heat_ship(&mut closing,0.4,true);
        closing.contacts=vec![tracked(Some(BodyKind::Ship),false,false,Vec2::new(0.5*AU,0.0))];
        let orders=Doctrine::default().orders(&closing);
        assert_eq!(radiator_commands(&orders,id),vec![false],"an open radiator shuts as soon as a threat is in reach");
        assert!(drive_limits(&orders,id).is_empty(),"below 0.7 a nearby threat does not impose cruise");

        let mut probe=encounter_view();
        let id=heat_ship(&mut probe,0.8,false);
        probe.contacts=vec![tracked(Some(BodyKind::Probe),false,false,Vec2::new(0.2*AU,0.0))];
        let orders=Doctrine::default().orders(&probe);
        assert_eq!(radiator_commands(&orders,id),vec![true],"a probe is not a reason to keep the radiators shut");
        assert!(drive_limits(&orders,id).is_empty());

        let mut stale=encounter_view();
        let id=heat_ship(&mut stale,0.8,false);
        let mut bearing=tracked(Some(BodyKind::Ship),false,false,Vec2::new(0.2*AU,0.0));
        bearing.track=None;
        stale.contacts=vec![bearing,tracked(Some(BodyKind::Ship),false,true,Vec2::new(0.2*AU,0.0))];
        let orders=Doctrine::default().orders(&stale);
        assert_eq!(radiator_commands(&orders,id),vec![true],"a stale track or a bearing with no position is not in reach");
        assert!(drive_limits(&orders,id).is_empty());

        let mut cool=encounter_view();
        let id=heat_ship(&mut cool,0.2,true);
        cool.contacts.clear();
        let orders=Doctrine::default().orders(&cool);
        assert_eq!(radiator_commands(&orders,id),vec![false],"radiators close again below a quarter tank");

        let mut held=encounter_view();
        let id=heat_ship(&mut held,0.4,true);
        held.contacts.clear();
        let orders=Doctrine::default().orders(&held);
        assert!(radiator_commands(&orders,id).is_empty(),"an open dump between 0.25 and 0.7 stays open in a clear picture");

        let mut restore=encounter_view();
        let id=heat_ship(&mut restore,0.4,false);
        let cruise=cruise_g(&restore.bodies.iter().find(|b|b.id==id).unwrap().thermal,restore.bodies.iter().find(|b|b.id==id).unwrap().ship_class.unwrap());
        restore.bodies.iter_mut().find(|b|b.id==id).unwrap().drive_limit=cruise*G0;
        restore.contacts=vec![tracked(Some(BodyKind::Ship),false,false,Vec2::new(0.5*AU,0.0))];
        let orders=Doctrine::default().orders(&restore);
        assert!((drive_limits(&orders,id).last().copied().unwrap_or(0.0)-max_g).abs()<1e-6,"heat at or under 0.7 restores the class maximum from cruise");
        assert!(radiator_commands(&orders,id).is_empty());

        let mut detour_limit=encounter_view();
        let id=heat_ship(&mut detour_limit,0.4,false);
        detour_limit.bodies.iter_mut().find(|b|b.id==id).unwrap().drive_limit=20.0*G0;
        detour_limit.contacts.clear();
        let orders=Doctrine::default().orders(&detour_limit);
        assert!(drive_limits(&orders,id).is_empty(),"a 20 g limit is not cruise and is left alone");

        let mut detour=encounter_view();
        let id=heat_ship(&mut detour,0.85,false);
        detour.contacts.clear();
        detour.bodies.iter_mut().find(|b|b.id==id).unwrap().pos=Vec2::ZERO;
        detour.objective.as_mut().unwrap().sensor_site=Some(crate::world::SensorSite {pos:Vec2::new(0.2*AU,0.0),sensors:crate::sensors::SensorSuite::FULL});
        let orders=Doctrine::default().orders(&detour);
        assert!(!radiator_commands(&orders,id).contains(&true),"a sensor-site detour does not open the radiators");
        assert!((drive_limits(&orders,id).last().copied().unwrap_or(0.0)-20.0).abs()<1e-6,"the detour keeps 20 g instead of cruise: {:?}",drive_limits(&orders,id));

        let mut dumping_detour=detour;
        heat_ship(&mut dumping_detour,0.85,true);
        dumping_detour.bodies.iter_mut().find(|b|b.id==id).unwrap().drive_limit=20.0*G0;
        let orders=Doctrine::default().orders(&dumping_detour);
        assert_eq!(radiator_commands(&orders,id),vec![false],"an open radiator closes for the detour immediately");
        assert!(drive_limits(&orders,id).is_empty(),"closing the radiators during a detour does not touch the 20 g limit");

        let mut repair=LocalSession::new(crate::scenario::transport_intercept_class(42,ShipClass::Destroyer)).view(Role::Faction(crate::scenario::RAIDER));
        repair.objective.as_mut().unwrap().sensor_site=None;
        let id=heat_ship(&mut repair,0.8,false);
        let ship=repair.bodies.iter_mut().find(|b|b.id==id).unwrap();
        ship.magazine=[0,0];
        ship.damage.damage.systems[crate::damage::System::Beam as usize]=crate::damage::Condition::Destroyed;
        ship.damage.damage.systems[crate::damage::System::Jump as usize]=crate::damage::Condition::Damaged;
        let pos=ship.pos;
        repair.contacts=vec![tracked(Some(BodyKind::Ship),false,false,pos+Vec2::new(0.4*AU,0.0))];
        let orders=Doctrine::default().orders(&repair);
        let cruise=cruise_g(&repair.bodies.iter().find(|b|b.id==id).unwrap().thermal,ShipClass::Destroyer);
        assert!(orders.iter().any(|c|matches!(c,Command::MoveTo {..})));
        assert!((drive_limits(&orders,id).last().copied().unwrap_or(0.0)-cruise).abs()<1e-6,"the repair escape uses the same cruise rule");
        assert!(!radiator_commands(&orders,id).contains(&true));
    }
}

#[cfg(test)]
mod survival_tests {
    use super::*;
    use crate::damage::{Condition,RepairGoal,System};
    use crate::session::{LocalSession,Role};
    fn view(class:ShipClass)->View {LocalSession::new(crate::scenario::transport_intercept_class(42,class)).view(Role::Faction(crate::scenario::RAIDER))}
    #[test]
    fn incapable_ships_escape_if_possible_or_surrender_instead_of_chasing() {
        for class in [ShipClass::Frigate,ShipClass::Destroyer] {
            let mut v=view(class);let b=v.bodies.iter_mut().find(|b|b.armed && b.controllable).unwrap();let id=b.id;
            b.magazine=[0,0];b.damage.damage.systems[System::Beam as usize]=Condition::Destroyed;
            let orders=Doctrine::default().orders(&v);
            assert!(orders.iter().any(|o|if class.has_jump_drive() {matches!(o,Command::Withdraw {body} if *body==id)} else {matches!(o,Command::Surrender {body} if *body==id)}));
            assert!(!orders.iter().any(|o|matches!(o,Command::KeepRange {..}|Command::Launch {..})));
        }
    }
    #[test]
    fn damaged_escape_system_is_repaired_and_irrecoverable_escape_surrenders() {
        let mut v=view(ShipClass::Destroyer);
        let b=v.bodies.iter_mut().find(|b|b.armed && b.controllable).unwrap();
        b.damage.damage.systems[System::Power as usize]=Condition::Damaged;
        b.damage.damage.hull=0.4*b.damage.damage.hull_max;
        let orders=Doctrine::default().orders(&v);
        assert!(!orders.iter().any(|o|matches!(o,Command::Withdraw {..}|Command::Surrender {..}|Command::SetRepairGoal {goal:RepairGoal::Escape,..})));
        assert!(orders.iter().any(|o|matches!(o,Command::KeepRange {..}|Command::Flyby {..}|Command::MoveTo {..})));
        let mut frigate=view(ShipClass::Frigate);
        let b=frigate.bodies.iter_mut().find(|b|b.armed && b.controllable).unwrap();
        b.damage.damage.hull=0.4*b.damage.damage.hull_max;
        assert!(!Doctrine::default().orders(&frigate).iter().any(|o|matches!(o,Command::Surrender {..}|Command::Withdraw {..})));
        let b=v.bodies.iter_mut().find(|b|b.armed && b.controllable).unwrap();
        b.magazine=[0,0];
        b.damage.damage.systems[System::Beam as usize]=Condition::Destroyed;
        b.damage.damage.systems[System::Repair as usize]=Condition::Destroyed;
        let orders=Doctrine::default().orders(&v);
        assert!(orders.iter().any(|o|matches!(o,Command::Surrender {..})));
        assert!(!orders.iter().any(|o|matches!(o,Command::Withdraw {..}|Command::MoveTo {..}|Command::KeepRange {..})));
    }
    #[test]
    fn healthy_ships_still_fight_and_spooling_ships_receive_no_new_helm_orders() {
        let mut v=view(ShipClass::Destroyer);
        assert!(!Doctrine::default().orders(&v).iter().any(|o|matches!(o,Command::Withdraw {..}|Command::Surrender {..})));
        let b=v.bodies.iter_mut().find(|b|b.armed && b.controllable).unwrap();
        b.jump=Some(crate::world::jump::JumpState::Spooling {destination:crate::kinematics::Vec2::ZERO,depart_at:600.0});
        assert!(Doctrine::default().orders(&v).is_empty());
    }
}
