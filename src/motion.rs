//! A spring for the launcher's height: it overshoots its target a little and settles back.

use std::f32::consts::PI;

/// Stiffness: how fast the spring moves (radians per second).
const OMEGA: f32 = 24.0;
/// Damping for small moves: overshoots by about 5% of the distance.
const BASE_ZETA: f32 = 0.7;
/// The most a move overshoots, in points, however far it goes.
const MAX_OVERSHOOT: f32 = 8.0;
/// Integration step; a frame's time is split into steps no longer than this.
const STEP_S: f32 = 1.0 / 480.0;

/// An underdamped spring towards a target. A new target keeps the current velocity, so a
/// target that changes mid-flight (results arriving in stages) bends the motion instead of
/// restarting it.
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    zeta: f32,
}

impl Spring {
    pub fn new(value: f32) -> Self {
        Self { value, velocity: 0.0, target: value, zeta: BASE_ZETA }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    /// Jump to `value` and rest there.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn set_target(&mut self, target: f32) {
        if target == self.target {
            return;
        }
        self.target = target;
        self.zeta = damping_for(target - self.value);
    }

    /// Advance by `dt` seconds; false once at rest on the target.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.velocity == 0.0 && self.value == self.target {
            return false;
        }
        let steps = (dt / STEP_S).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            let accel = -2.0 * self.zeta * OMEGA * self.velocity - OMEGA * OMEGA * (self.value - self.target);
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
        if (self.value - self.target).abs() < 0.25 && self.velocity.abs() < 4.0 {
            self.snap(self.target);
            return false;
        }
        true
    }
}

/// Fraction of the distance an underdamped spring at rest overshoots by.
fn overshoot_fraction(zeta: f32) -> f32 {
    (-zeta * PI / (1.0 - zeta * zeta).sqrt()).exp()
}

/// Damping for a move of `distance` points: the base damping, or more, so the overshoot
/// stays within `MAX_OVERSHOOT`.
fn damping_for(distance: f32) -> f32 {
    let d = distance.abs();
    if d * overshoot_fraction(BASE_ZETA) <= MAX_OVERSHOOT {
        return BASE_ZETA;
    }
    let l = -(MAX_OVERSHOOT / d).ln() / PI;
    l / (1.0 + l * l).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run from `from` to `to` at 60 fps; returns (furthest past `to`, seconds to rest).
    fn run(from: f32, to: f32) -> (f32, f32) {
        let mut s = Spring::new(from);
        s.set_target(to);
        let sign = (to - from).signum();
        let (mut peak, mut t) = (0.0f32, 0.0);
        while s.step(1.0 / 60.0) {
            t += 1.0 / 60.0;
            peak = peak.max((s.value() - to) * sign);
            assert!(t < 2.0, "never settles");
        }
        assert_eq!(s.value(), to);
        (peak, t)
    }

    #[test]
    fn a_row_overshoots_a_couple_of_points() {
        let (peak, _) = run(200.0, 246.0);
        assert!((1.5..3.0).contains(&peak), "{peak}");
        let (peak, _) = run(246.0, 200.0);
        assert!((1.5..3.0).contains(&peak), "{peak}");
    }

    #[test]
    fn a_long_move_overshoots_at_most_eight_points() {
        let (peak, _) = run(150.0, 380.0);
        assert!((6.5..=8.2).contains(&peak), "{peak}");
        let (peak, t) = run(380.0, 60.0);
        assert!(peak <= 8.2, "{peak}");
        assert!(t < 0.6, "{t}");
    }

    #[test]
    fn a_new_target_keeps_the_velocity() {
        let mut s = Spring::new(100.0);
        s.set_target(300.0);
        s.step(0.05);
        let (before, v) = (s.value(), s.velocity);
        s.set_target(200.0);
        assert_eq!((s.value(), s.velocity), (before, v));
        while s.step(1.0 / 60.0) {}
        assert_eq!(s.value(), 200.0);
    }

    #[test]
    fn at_rest_it_does_not_move() {
        let mut s = Spring::new(60.0);
        assert!(!s.step(1.0 / 60.0));
        s.set_target(60.0);
        assert!(!s.step(1.0 / 60.0));
    }
}
