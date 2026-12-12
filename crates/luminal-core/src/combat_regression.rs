//! Cross-system regressions for the missile/evasion/ping balance pass.
use super::*;

fn inbound(payload:Payload,range:f64)->(World,BodyId) {
    let specs=(0..2).map(|i|BodySpec {name:format!("Ship {i}"),kind:BodyKind::Ship,faction:FactionId(i),
        state:State {pos:Vec2::new(i as f64*range,0.0),vel:Vec2::ZERO},thrust:Vec2::ZERO,magazine:10}).collect();
    let mut w=World::new(System {bodies:vec![]},specs,0.0,8);
    for b in &mut w.bodies {b.controls.ecm=controls::Mode::Off;b.controls.evade=controls::Mode::Off;}
    let c=w.contact_id(FactionId(1),BodyId(0));
    w.perceptions.get_mut(&FactionId(1)).unwrap().ingest(Observation {contact:c,sensor:BodyId(1),origin:Vec2::new(range,0.0),
        detection:sensors::DetectionLevel::Resolved,emitted_at:0.0,sensor_received_at:0.0,decider_received_at:0.0,source:Source::Emission,snr:1e12,
        measurement:Measurement::BearingRange {bearing:std::f64::consts::PI,range,sigma_range:0.1,sigma_bearing:1e-9}},&w.system);
    let id=w.launch(BodyId(1),c,payload).unwrap();
    (w,id)
}

fn quiet_lrm()->(World,BodyId) {
    let (mut w,id)=inbound(Payload::Nuclear,2.*AU);
    // Isolate detection of a missile whose earlier boost was never observed.
    w.probability_flights.remove(&id);
    w.bodies[id.0 as usize].trajectory=Trajectory::new(0.0,State {pos:Vec2::new(0.2*AU,0.0),vel:Vec2::ZERO});
    w.bodies[id.0 as usize].missile.as_mut().unwrap().phase=Phase::Cruise;
    (w,id)
}
fn resolved(w:&World,id:BodyId)->bool {
    w.association.get(&(FactionId(0),id)).and_then(|c|w.perceptions[&FactionId(0)].contacts.get(c))
        .is_some_and(|c|c.detection(w.time)>=sensors::DetectionLevel::Resolved)
}

#[test]
fn a_visible_volley_gives_one_early_warning_and_no_free_round_markers() {
    use crate::session::{LocalSession,Role};
    let (mut w,round)=inbound(Payload::Nuclear,1.3*AU);
    let delay=1.3*AU/crate::units::C;
    let defender=FactionId(0);
    let attacker=FactionId(1);
    // A second volley is already on the way when the first light arrives.
    let second_at=Payload::Nuclear.launch_interval();
    w.advance_to(second_at);
    let target=w.association[&(attacker,BodyId(0))];
    let other=w.launch(BodyId(1),target,Payload::Nuclear).unwrap();
    w.advance_to(delay-1.);
    assert!(w.launch_flares(defender).is_empty());
    w.advance_to(delay+15.);
    let source=w.association[&(defender,BodyId(1))];
    let seen=w.launch_flares(defender);
    assert_eq!(seen.len(),1);
    assert!(seen[&source]>=delay-0.01);
    w.advance_to(delay+35.);
    assert_eq!(seen,w.launch_flares(defender),"residue cannot replay the alert");
    w.advance_to(second_at+delay+15.);
    assert!(w.launch_flares(defender)[&source]>seen[&source]);
    assert!(!resolved(&w,round) && !resolved(&w,other));
    let session=LocalSession::new(w);
    assert!(session.view(Role::Faction(attacker)).launch_flares.is_empty());
    assert!(session.view(Role::Spectator).launch_flares.is_empty());
    assert_eq!(session.view(Role::Faction(defender)).launch_flares.len(),1);
}

#[test]
fn no_warning_for_an_unobserved_flash_or_for_its_fading_residue() {
    let (mut w,_)=inbound(Payload::Nuclear,0.4*AU);
    w.bodies[0].sensors=sensors::SensorSuite {passive:false,active:false,direction_finding:false};
    w.advance_to(240.);
    assert!(w.launch_flares(FactionId(0)).is_empty());
    w.bodies[0].sensors=sensors::SensorSuite::FULL;
    w.advance_to(270.);
    assert!(w.launch_flares(FactionId(0)).is_empty());
}

#[test]
fn a_fast_display_tick_yields_at_the_first_missile_marker() {
    use crate::session::{Command,LocalSession,Role};
    let (mut w,id)=inbound(Payload::Kinetic,8.*crate::units::LIGHT_SECOND);
    w.bodies[0].controllable=true;
    let mut session=LocalSession::new(w);
    let f=FactionId(0);
    let role=Role::Faction(f);
    session.set_watch(Some(f));
    session.command(role,Command::SetWarp(1000.)).unwrap();
    session.command(role,Command::SetPaused(false)).unwrap();
    session.tick_realtime(0.1);
    let view=session.view(role);
    assert!(view.contacts.iter().any(|c|c.resolved_missile));
    assert!(!view.paused && view.warp==1000. && view.time<100.,"{id:?} should still be in flight");
}

#[test]
fn real_flights_show_the_launch_flare_then_the_round_then_automatic_defence() {
    use crate::units::LIGHT_SECOND;
    for (payload,start) in [(Payload::Nuclear,0.4*AU),(Payload::Kinetic,65.*LIGHT_SECOND)] {
        let (mut w,id)=inbound(payload,start);
        w.bodies[0].interceptor_battery=Some(interceptor::Battery {rounds:20,launched:0,ready_at:0.,status:"Ready"});
        w.fit_point_defence(BodyId(0));
        let mut first_marker=None;
        let mut first_ship=None;
        while w.time<5000. && w.bodies[id.0 as usize].alive_at(w.time) {
            w.advance_to(w.time+5.);
            if resolved(&w,BodyId(1)) {first_ship.get_or_insert(w.time);}
            if resolved(&w,id) {first_marker.get_or_insert(w.time);}
            if w.bodies[0].interceptor_battery.unwrap().launched>0 {break;}
        }
        let first=first_marker.expect("incoming round should receive a marker");
        assert!(first_ship.is_some_and(|seen|seen<first),"{payload:?} launcher should show first");
        assert!(w.bodies[0].interceptor_battery.unwrap().launched>0);
        assert!(w.time-first>=SENSOR_FRAME_S.value,"{payload:?} should leave time for the player to react");
    }
}

#[test]
fn ping_finds_unseen_cruising_lrm_after_echo_but_outside_interceptor_ring() {
    let (mut w,id)=quiet_lrm();
    w.bodies[0].interceptor_battery=Some(interceptor::Battery {rounds:20,launched:0,ready_at:0.0,status:"Ready"});
    w.fit_point_defence(BodyId(0));
    w.advance_to(30.0);
    assert!(!resolved(&w,id));
    assert_eq!(w.bodies[0].interceptor_battery.unwrap().launched,0);
    assert!(w.ping(BodyId(0)));
    w.advance_to(100.0);
    assert!(!resolved(&w,id),"must wait for round-trip light, not the ping click");
    w.advance_to(30.0+0.4*AU/crate::units::C+12.0);
    assert!(resolved(&w,id));
    assert_eq!(w.bodies[0].interceptor_battery.unwrap().launched,0);
}

#[test]
fn ping_no_longer_gives_ship_range_sight_of_missiles() {
    let (mut w,id)=quiet_lrm();
    w.bodies[id.0 as usize].trajectory=Trajectory::new(0.,State {
        pos:Vec2::new(0.4*AU,0.),vel:Vec2::ZERO});
    assert!(w.ping(BodyId(0)));
    w.advance_to(0.8*AU/crate::units::C+20.);
    assert!(!resolved(&w,id));
}

#[test]
fn powered_rounds_need_a_close_sighting_even_in_terminal_flight() {
    use crate::units::{G0,LIGHT_SECOND};
    for (payload,phase) in [(Payload::Nuclear,Phase::Terminal),(Payload::Kinetic,Phase::Burn)] {
        for (distance,expected) in [(50.,false),(40.,true)] {
            let (mut w,id)=quiet_lrm();
            let b=&mut w.bodies[id.0 as usize];
            let missile=b.missile.as_mut().unwrap();
            missile.payload=payload;
            missile.phase=phase;
            b.trajectory=Trajectory::new(0.,State {pos:Vec2::new(distance*LIGHT_SECOND,0.),vel:Vec2::ZERO});
            b.trajectory.set_thrust(0.,Vec2::new(-payload.acceleration_g()*G0,0.)).unwrap();
            w.refresh_resolved_missiles();
            assert!(!resolved(&w,id),"no instant marker");
            w.advance_to(distance-1.);
            assert!(!resolved(&w,id),"wait for light");
            w.advance_to(80.);
            assert_eq!(resolved(&w,id),expected,"{payload:?} at {distance} ls");
        }
    }
}

#[test]
fn a_boost_acquisition_survives_dark_cruise() {
    let (mut w,id)=quiet_lrm();
    w.bodies[id.0 as usize].missile.as_mut().unwrap().phase=Phase::Burn;
    w.refresh_missile_contact(FactionId(0),id);
    w.bodies[id.0 as usize].missile.as_mut().unwrap().phase=Phase::Cruise;
    w.time=600.0;w.refresh_resolved_missiles();assert!(resolved(&w,id));
}

#[test]
fn outer_range_cost_survives_ping_support_without_a_hard_cutoff() {
    use weapon_probability::{hit_chance,supported_hit_chance};
    for p in Payload::ALL {
        let chance=|fraction:f64,bonus|supported_hit_chance(p,p.engagement_range()*fraction,1.,0.,0.,1.,bonus);
        let outer=chance(1.,0.);
        assert_eq!(hit_chance(p,p.engagement_range(),1.,0.,0.,1.),outer);
        assert!(outer > 0.35 && outer < 0.43);
        assert!(chance(1.,1.) > outer && chance(1.,1.) < 0.5);
        assert!(chance(0.5,0.) > 0.85);
        for bonus in [0.,0.5,1.] {
            assert!([0.5,0.75,1.,1.05].windows(2).all(|r|chance(r[0],bonus)>chance(r[1],bonus)));
            assert!(chance(1.05,bonus)>0.);
        }
    }
}

#[test]
fn active_fire_control_expires_and_missile_seeker_echoes_do_not_grant_ship_ping_bonus() {
    let (mut w,id)=quiet_lrm();
    let faction=FactionId(1);let c=w.association[&(faction,BodyId(0))];
    let mut obs=w.perceptions[&faction].contacts[&c].last;
    obs.source=Source::Echo;obs.sensor=BodyId(1);
    w.perceptions.get_mut(&faction).unwrap().ingest(obs,&w.system);
    let contact=&w.perceptions[&faction].contacts[&c];
    assert_eq!(contact.active_fire_control(0.0,|sensor|sensor==BodyId(1)),1.0);
    assert_eq!(contact.active_fire_control(76.0,|_|true),0.0);
    obs.sensor=id;
    w.perceptions.get_mut(&faction).unwrap().ingest(obs,&w.system);
    assert_eq!(w.perceptions[&faction].contacts[&c].active_fire_control(0.0,|sensor|sensor==BodyId(0)),0.0);
}

#[test]
fn damaged_power_or_screens_cap_charge_without_instant_recharge_on_repair() {
    use crate::damage::{Condition,System as S};
    for casualties in [vec![S::Power],vec![S::Screens],vec![S::Power,S::Screens]] {
        let (mut w,_)=quiet_lrm();let b=&mut w.bodies[0];
        b.has_screen=true;b.screen_up=true;b.thermal.field=1.0;
        for s in &casualties {b.damage.systems[*s as usize]=Condition::Damaged;}
        b.advance_thermal(0.0);
        assert_eq!(b.screen_available(),0.5);
        b.thermal.field=0.2;b.advance_thermal(60.0);
        assert!((b.screen_available()-0.202).abs()<1e-8,"normal recharge at damaged cap");
        b.advance_thermal(30_000.0);assert_eq!(b.screen_available(),0.5);
        for s in &casualties {b.damage.systems[*s as usize]=Condition::Intact;}
        assert_eq!(b.screen_available(),0.5,"repair restores ceiling, not charge");
        b.advance_thermal(30_060.0);assert!((b.screen_available()-0.502).abs()<1e-8);
        b.advance_thermal(60_000.0);assert_eq!(b.screen_available(),1.0);
    }
}
