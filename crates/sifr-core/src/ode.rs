//! Solutions of differential equations `dx/dt = fn(x, t)`, by the classic
//! Runge-Kutta method on a fixed grid of time steps `dt` from `t0`.
//!
//! The grid does not depend on how far the solution is drawn, so a curve
//! that draws on (its domain's end tweened) keeps every point it has, and a
//! point riding the solution (`path(t)`) sits on the drawn curve.

use std::cell::{Cell, RefCell};

use crate::scene::FunctionState;

/// The solution an `ode` or `ode3d` node describes at this frame: its
/// `fn` from `start` at the domain's first time, stepping by `dt`.
pub fn solution(node: &crate::scene::NodeState) -> Option<Solution> {
    let f = node.functions.get("fn")?.clone();
    let start = node.prop("start")?.as_vector()?.to_vec();
    let t0 = node
        .prop("domain")
        .and_then(|d| d.as_vector()?.first().copied())
        .unwrap_or(0.0);
    let dt = node
        .prop("dt")
        .and_then(crate::document::Value::as_number)
        .unwrap_or(0.01);
    Some(Solution::new(f, start, t0, dt))
}

/// What an `ode` or `ode3d` node's solution depends on: its `fn` (formula
/// and the values it reads), `start`, first time and `dt`, not how far the
/// curve is drawn.
pub fn key(node: &crate::scene::NodeState) -> String {
    let f = node.functions.get("fn");
    let t0 = node
        .prop("domain")
        .and_then(|d| d.as_vector()?.first().copied());
    format!(
        "{:?} {:?} {:?} {:?} {:?}",
        f.map(|f| &f.source),
        f.map(|f| &f.captured),
        node.prop("start"),
        t0,
        node.prop("dt")
    )
}

/// The `path(t)` of an `ode` or `ode3d` node.
pub fn build(node: &crate::scene::NodeState) -> Option<std::rc::Rc<dyn crate::registry::Sampled>> {
    Some(std::rc::Rc::new(solution(node)?))
}

impl crate::registry::Sampled for Solution {
    fn at(&self, args: &[f64]) -> Option<Vec<f64>> {
        Solution::at(self, *args.first()?)
    }

    fn until(&self, t: f64) -> Vec<Vec<f64>> {
        Solution::until(self, t)
    }
}

/// How far an `ode` or `ode3d` node draws its solution: its domain's end.
pub fn drawn_until(node: &crate::scene::NodeState) -> f64 {
    node.prop("domain")
        .and_then(|d| d.as_vector()?.get(1).copied())
        .unwrap_or(10.0)
}

/// The states an `ode` or `ode3d` node draws: handed over by evaluation, or
/// solved here.
pub fn drawn_states(node: &crate::scene::NodeState) -> Vec<Vec<f64>> {
    if !node.solved.is_empty() {
        return node.solved.clone();
    }
    solution(node).map_or_else(Vec::new, |s| s.until(drawn_until(node)))
}

/// The most steps a solution takes; longer ones stop there.
pub const MAX_STEPS: usize = 200_000;

/// A solution, computed as far as it is asked for.
#[derive(Debug)]
pub struct Solution {
    f: FunctionState,
    t0: f64,
    dt: f64,
    dim: usize,
    /// States at `t0 + k dt`; it stops growing where the state stops being
    /// finite.
    table: RefCell<Vec<Vec<f64>>>,
    ended: Cell<bool>,
}

impl Solution {
    /// From `start` at `t0`, stepping by `dt` (a non-positive or
    /// non-finite `dt` is taken as 0.01).
    pub fn new(f: FunctionState, start: Vec<f64>, t0: f64, dt: f64) -> Solution {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.01 };
        let dim = start.len();
        let ended = !start.iter().all(|x| x.is_finite());
        Solution {
            f,
            t0,
            dt,
            dim,
            table: RefCell::new(vec![start]),
            ended: Cell::new(ended),
        }
    }

    fn rate(&self, x: &[f64], t: f64) -> Option<Vec<f64>> {
        let mut args = x.to_vec();
        // A field of the state alone (fn(x, y)) does not read the time.
        if self.f.vars.len() > self.dim {
            args.push(t);
        }
        let v = self.f.call_vec(&args).ok()?;
        (v.len() == self.dim && v.iter().all(|c| c.is_finite())).then_some(v)
    }

    /// One Runge-Kutta step of size `h` from `x` at `t`.
    fn step(&self, x: &[f64], t: f64, h: f64) -> Option<Vec<f64>> {
        let along = |a: &[f64], k: &[f64], s: f64| -> Vec<f64> {
            a.iter().zip(k).map(|(a, k)| a + s * k).collect()
        };
        let k1 = self.rate(x, t)?;
        let k2 = self.rate(&along(x, &k1, h / 2.0), t + h / 2.0)?;
        let k3 = self.rate(&along(x, &k2, h / 2.0), t + h / 2.0)?;
        let k4 = self.rate(&along(x, &k3, h), t + h)?;
        let next: Vec<f64> = (0..self.dim)
            .map(|i| x[i] + h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]))
            .collect();
        next.iter().all(|c| c.is_finite()).then_some(next)
    }

    /// Grow the table to index `k` if it can; how many states it has.
    fn reach(&self, k: usize) -> usize {
        let k = k.min(MAX_STEPS);
        let mut table = self.table.borrow_mut();
        while table.len() <= k && !self.ended.get() {
            let i = table.len() - 1;
            let t = self.t0 + i as f64 * self.dt;
            match self.step(&table[i], t, self.dt) {
                Some(next) => table.push(next),
                None => self.ended.set(true),
            }
        }
        table.len()
    }

    /// The state at time `t` (the start before `t0`); `None` past where the
    /// solution stops (it left the numbers, or ran `MAX_STEPS` steps).
    pub fn at(&self, t: f64) -> Option<Vec<f64>> {
        if !t.is_finite() {
            return None;
        }
        if t <= self.t0 {
            return Some(self.table.borrow()[0].clone());
        }
        let s = (t - self.t0) / self.dt;
        let k = s.floor() as usize;
        if self.reach(k) <= k {
            return None;
        }
        let table = self.table.borrow();
        let rest = t - (self.t0 + k as f64 * self.dt);
        if rest <= self.dt * 1e-9 {
            return Some(table[k].clone());
        }
        self.step(&table[k], self.t0 + k as f64 * self.dt, rest)
    }

    /// The states from `t0` to `t1` along the grid, ending exactly at `t1`
    /// (or where the solution stops).
    pub fn until(&self, t1: f64) -> Vec<Vec<f64>> {
        if !(t1.is_finite() && t1 > self.t0) {
            return vec![self.table.borrow()[0].clone()];
        }
        let s = (t1 - self.t0) / self.dt;
        let k = s.floor() as usize;
        let have = self.reach(k);
        let mut out: Vec<Vec<f64>> = self.table.borrow()[..have.min(k + 1)].to_vec();
        if have > k
            && let Some(end) = self.at(t1)
            && (s - k as f64) > 1e-9
        {
            out.push(end);
        }
        out
    }
}
