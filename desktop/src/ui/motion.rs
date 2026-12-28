//! 对应旧版 CSS 过渡。重新触发时从当前值开始，反向切换不会跳帧。
use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Default)]
pub enum Ease {
    #[default]
    Out,
    In,
    InOut,
    Spring,
}

impl Ease {
    pub fn apply(self, x: f32) -> f32 {
        let (x1, y1, x2, y2) = match self {
            Self::Out => (0.215, 0.61, 0.355, 1.),
            Self::In => (0.55, 0.055, 0.675, 0.19),
            Self::InOut => (0.645, 0.045, 0.355, 1.),
            Self::Spring => (0.34, 1.56, 0.64, 1.),
        };
        if x <= 0. || x >= 1. {
            return x.clamp(0., 1.);
        }
        let cubic = |t: f32, a: f32, b: f32| 3. * t * (1. - t) * ((1. - t) * a + t * b) + t * t * t;
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..13 {
            let mid = (lo + hi) * 0.5;
            if cubic(mid, x1, x2) < x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        cubic((lo + hi) * 0.5, y1, y2)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Tween {
    start: Option<Instant>,
    from: f32,
    pub to: f32,
    ms: f32,
    ease: Ease,
}
impl Tween {
    pub fn fixed(value: f32) -> Self {
        Self {
            to: value,
            ..Default::default()
        }
    }
    pub fn open(&self) -> bool {
        self.to > 0.
    }
    pub fn active(&self) -> bool {
        self.fraction() < 1.
    }
    pub fn fraction(&self) -> f32 {
        self.start.map_or(1., |s| {
            (s.elapsed().as_secs_f32() * 1000. / self.ms).min(1.)
        })
    }
    pub fn value(&self) -> f32 {
        self.from + (self.to - self.from) * self.ease.apply(self.fraction())
    }
    pub fn set(&mut self, to: f32, ms: u32, ease: Ease, cx: &App) {
        if self.to == to {
            return;
        }
        if cx.reduce_motion() || ms == 0 {
            *self = Self::fixed(to);
        } else {
            *self = Self {
                start: Some(Instant::now()),
                from: self.value(),
                to,
                ms: ms as f32,
                ease,
            };
        }
    }
    pub fn frame(&self, w: &Window) -> f32 {
        if self.active() {
            w.request_animation_frame();
        }
        self.value()
    }
}

#[derive(Default)]
pub struct Transitions {
    pub lyrics: Tween,
    pub queue: Tween,
    pub pressed: Tween,
    pub settings: [Tween; 2],
    pub provider: Tween,
    pub scroll: Tween,
    pub previous_lyric: usize,
    pub line: Tween,
    pub refresh: Option<(&'static str, Instant)>,
}
