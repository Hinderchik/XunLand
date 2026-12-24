//! Damped harmonic oscillator used for every animated dimension of the island.

/// One degree of freedom: `m * x'' + c * x' + k * (x - target) = 0`.
#[derive(Clone, Debug)]
pub struct Spring {
    pub value: f64,
    pub target: f64,
    pub velocity: f64,
}

impl Spring {
    pub fn new(value: f64) -> Self {
        Self {
            value,
            target: value,
            velocity: 0.0,
        }
    }

    pub fn set_target(&mut self, target: f64) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f64) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Integrate the spring with semi-implicit Euler and fixed sub-steps.
    /// Sub-stepping keeps the simulation stable even when a frame is late
    /// (large `dt`) or the user chooses a very stiff spring in `config.toml`.
    pub fn step(&mut self, dt: f64, stiffness: f64, damping: f64, mass: f64) {
        if dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.050);
        let mass = mass.max(0.05);
        let sub = ((dt / 0.0025).ceil() as usize).clamp(1, 24);
        let h = dt / sub as f64;
        for _ in 0..sub {
            let force = -stiffness * (self.value - self.target) - damping * self.velocity;
            let accel = force / mass;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
        // Kill tiny residual motion so an idle island consumes no CPU wakeups.
        if (self.value - self.target).abs() < 0.005 && self.velocity.abs() < 0.02 {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.01 && self.velocity.abs() < 0.05
    }
}

/// Small helper for springy 0..1 scalars (hover, bubble split, equalizer).
#[derive(Clone, Debug)]
pub struct ScalarSpring {
    pub spring: Spring,
}

impl ScalarSpring {
    pub fn new(value: f64) -> Self {
        Self {
            spring: Spring::new(value),
        }
    }

    pub fn value(&self) -> f64 {
        self.spring.value
    }

    pub fn set_target(&mut self, target: f64) {
        self.spring.set_target(target);
    }

    pub fn step(&mut self, dt: f64, stiffness: f64, damping: f64, mass: f64) {
        self.spring.step(dt, stiffness, damping, mass);
    }

    /// Clamped 0..1 value for drawing.
    pub fn unit(&self) -> f64 {
        self.spring.value.clamp(0.0, 1.0)
    }
}

/// Ease-out cubic for short one-shot visual effects.
pub fn ease_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if (edge1 - edge0).abs() < f64::EPSILON {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_and_may_overshoot() {
        let mut s = Spring::new(0.0);
        s.set_target(100.0);
        let mut max = 0.0_f64;
        for _ in 0..240 {
            s.step(1.0 / 120.0, 420.0, 26.0, 1.0);
            max = max.max(s.value);
        }
        assert!(max > 100.0, "underdamped spring should overshoot");
        assert!((s.value - 100.0).abs() < 1.0);
    }
}
