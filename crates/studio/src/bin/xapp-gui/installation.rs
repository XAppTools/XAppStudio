//! Interpolate device reports without estimating the amount of data transferred.
use std::time::Instant;

pub(super) struct Progress {
    started: Instant,
    changed: Instant,
    from: f32,
    target: f32,
    pub value: f32,
    pub pulse: f32,
    completion: Option<String>,
}

impl Progress {
    pub fn new(now: Instant) -> Self {
        Self {
            started: now,
            changed: now,
            from: 0.,
            target: 0.,
            value: 0.,
            pulse: 0.18,
            completion: None,
        }
    }

    pub fn report(&mut self, percent: i32, now: Instant) {
        // The proxy may send 100 before returning the final installation status.
        let target = percent.clamp(0, 99) as f32;
        if target > self.target {
            self.changed = now;
            self.from = self.value;
            self.target = target;
        }
    }

    pub fn finish(&mut self, summary: String, now: Instant) {
        self.changed = now;
        self.from = self.value;
        self.target = 100.;
        self.completion = Some(summary);
    }

    pub fn frame(&mut self, now: Instant) -> Option<String> {
        let elapsed = now.saturating_duration_since(self.changed).as_secs_f32();
        let t = (elapsed / 0.45).min(1.);
        let eased = t * t * (3. - 2. * t);
        self.value = self
            .value
            .max(self.from + (self.target - self.from) * eased)
            .min(self.target);
        let age = now.saturating_duration_since(self.started).as_secs_f32();
        self.pulse = 0.5 - 0.32 * (age * 3.).cos();
        if elapsed >= 0.6 {
            return self.completion.take();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn install_sparse_reports_animate_without_inventing_progress() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut bar = Progress::new(start);
        let initial = bar.pulse;
        assert!(bar.frame(at(500)).is_none());
        assert_ne!(bar.pulse, initial);
        assert_eq!(bar.value, 0.);
        bar.report(25, at(500));
        bar.frame(at(725));
        assert!((bar.value - 12.5).abs() < 0.01);
        bar.report(25, at(750));
        bar.report(5, at(800));
        bar.frame(at(1000));
        assert_eq!(bar.value, 25.);
        bar.finish("OK".into(), at(1500));
        assert!(bar.frame(at(1725)).is_none());
        assert!(bar.value > 25. && bar.value < 100.);
        assert!(bar.frame(at(2000)).is_none());
        assert_eq!(bar.value, 100.);
        assert_eq!(bar.frame(at(2200)).as_deref(), Some("OK"));
    }
}
