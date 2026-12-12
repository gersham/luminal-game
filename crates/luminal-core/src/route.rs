//! Best-effort continuous flight through user-drawn control points.
use crate::kinematics::{State,Vec2};

#[derive(Clone,Debug)]
pub struct FlightRoute {
    pub points:Vec<Vec2>,
    pub progress:f64,
}

impl FlightRoute {
    pub fn new(start:Vec2,point:Vec2)->Self {Self {points:vec![start,point],progress:0.0}}
    pub fn sample(&self,progress:f64)->Vec2 {
        let end=self.points.len()-1;
        let u=progress.clamp(0.0,end as f64);
        let i=(u.floor() as usize).min(end-1);
        let t=u-i as f64;
        let p0=self.points[i.saturating_sub(1)];
        let p1=self.points[i];let p2=self.points[i+1];let p3=self.points[(i+2).min(end)];
        // Short legs between long ones must never loop back on themselves.
        // Share each knot's tangent and limit it to the shorter adjacent leg.
        let tangent = |a: Vec2, b: Vec2| {
            (a.normalized() + b.normalized()) * (0.5 * a.length().min(b.length()))
        };
        let leg = p2 - p1;
        let entry = if i == 0 { leg } else { tangent(p1 - p0, leg) };
        let exit = if i + 1 == end { leg } else { tangent(leg, p3 - p2) };
        p1 + leg * (t * t * (3.0 - 2.0 * t))
            + entry * (t * (1.0 - t).powi(2)) - exit * (t * t * (1.0 - t))
    }

    /// Thrust, monotonic curve progress, and whether the last point was passed.
    pub fn guide(&self,state:State,accel:f64,gravity:Vec2)->(Vec2,f64,bool) {
        let end=(self.points.len()-1) as f64;
        let mut progress=self.progress;
        let mut nearest=f64::INFINITY;
        let stop=(self.progress.floor()+2.0).min(end);
        let count=((stop-self.progress)*32.0).ceil().max(1.0) as usize;
        let mut previous=self.sample(self.progress);
        for i in 1..=count {
            let u=self.progress+(stop-self.progress)*i as f64/count as f64;
            let current=self.sample(u);let delta=current-previous;
            let fraction=((state.pos-previous).dot(delta)/delta.dot(delta).max(1e-12)).clamp(0.0,1.0);
            let distance=(state.pos-(previous+delta*fraction)).length();
            if distance<nearest {
                nearest=distance;
                progress=self.progress+(stop-self.progress)*(i as f64-1.0+fraction)/count as f64;
            }
            previous=current;
        }
        let last=*self.points.last().unwrap();
        let tangent=(last-self.points[self.points.len()-2]).normalized();
        if progress>=end-0.02 && (state.pos-last).dot(tangent)>=0.0 {
            return (Vec2::ZERO,end,true);
        }
        if accel<=0.0 {return (Vec2::ZERO,progress,false);}
        // One cruise speed for the course. Passing a closely spaced pair of
        // markers on a straight no longer demands a brake and a second burn.
        let span = self.points.windows(2).map(|p| (p[1] - p[0]).length()).sum::<f64>() / end;
        let speed=(accel*span).sqrt().max(1.0);
        let min_response = 2.0 * crate::params::SENSOR_FRAME_S.value;
        let lookahead=(state.vel.length().powi(2)/(2.0*accel)).max(span*0.1).max(speed * min_response);
        let mut remaining=lookahead;
        let on_curve = self.sample(progress);
        let mut aim=on_curve;
        let mut u=progress;
        while u<end && remaining>0.0 {
            let next=(u+0.05).min(end);let point=self.sample(next);
            let delta=point-aim;let length=delta.length();
            if length>=remaining {aim=aim+delta.normalized()*remaining;remaining=0.0;}
            else {aim=point;remaining-=length;}
            u=next;
        }
        if remaining>0.0 {aim=aim+tangent*remaining;}
        // Follow the bend ahead. Within a narrow corridor, leave a parallel
        // course alone instead of constantly steering back to the centreline.
        let error = on_curve - state.pos;
        let correction = error.normalized() * (error.length() - 0.06 * lookahead).max(0.0);
        let desired_velocity=(aim - on_curve + correction).normalized()*speed;
        let response=(lookahead/speed).clamp(min_response,300.0);
        let thrust=(desired_velocity-state.vel)*(1.0/response)-gravity;
        (crate::autopilot::clamp(thrust, accel),progress,false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closely_spaced_markers_do_not_reverse_a_straight_run() {
        let mut route = FlightRoute {
            points: [0., 200_000., 222_000., 650_000., 700_000.].map(|x| Vec2::new(x, 0.)).to_vec(),
            progress: 0.,
        };
        let mut ship = State { pos: Vec2::new(0., 50.), vel: Vec2::ZERO };
        for _ in 0..300 {
            let (thrust, progress, passed) = route.guide(ship, 1., Vec2::ZERO);
            assert!(thrust.x >= 0. && thrust.y.abs() < 1e-9, "{thrust:?} at {progress}");
            assert!(progress >= route.progress);
            route.progress = progress;
            if passed {
                assert!(ship.pos.x >= 700_000. && ship.vel.x > 0.);
                return;
            }
            ship = crate::kinematics::advance(ship, thrust, crate::params::SENSOR_FRAME_S.value);
        }
        panic!("did not finish the route");
    }
    #[test] fn curve_passes_through_control_points() {
        let route=FlightRoute {points:vec![Vec2::ZERO,Vec2::new(1000.0,500.0),Vec2::new(2000.0,0.0)],progress:0.0};
        for (i,p) in route.points.iter().enumerate() {assert!((route.sample(i as f64)-*p).length()<1e-9);}
        let (thrust,_,done)=route.guide(State {pos:Vec2::ZERO,vel:Vec2::ZERO},1.0,Vec2::ZERO);
        assert!(thrust.x>0.0 && thrust.y>0.0 && thrust.length()<=1.0+1e-9 && !done);
    }
    #[test] fn flies_through_curve_without_stopping_and_coasts_at_end() {
        let mut route=FlightRoute {points:vec![Vec2::ZERO,Vec2::new(10_000.0,2000.0),Vec2::new(20_000.0,0.0)],progress:0.0};
        let mut state=State {pos:Vec2::ZERO,vel:Vec2::ZERO};
        let mut passed_middle=false;
        for _ in 0..2000 {
            let (thrust,progress,done)=route.guide(state,1.0,Vec2::ZERO);
            assert!(progress>=route.progress && thrust.length()<=1.0+1e-9);
            route.progress=progress;
            if progress>=1.0 && !passed_middle {assert!(state.vel.length()>10.0);passed_middle=true;}
            if done {assert!(passed_middle && state.vel.length()>10.0);assert_eq!(thrust,Vec2::ZERO);return;}
            state=crate::kinematics::advance(state,thrust,1.0);
        }
        panic!("route did not complete");
    }
}
