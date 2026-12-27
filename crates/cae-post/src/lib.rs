//! CAE 结果后处理，包含位移对齐、时序与曲线、应力、误差统计和样本分布。各列使用一致单位。
//!
//! ```
//! use cae_post::history::first_reach_by;
//!
//! // 在首次达到阈值的位置读取同一时刻的另一个量。
//! let values = [0., 0.25, 0.75, 0.5];
//! let hit = first_reach_by(&values, 0.5, |&x| Some(x))?;
//! let time = hit.map(|h| h.interpolate(&[0., 2., 4., 6.])).transpose()?;
//! assert_eq!(time, Some(3.));
//! # Ok::<(), cae_post::history::Error>(())
//! ```

pub mod alignment;
pub mod distribution;
pub mod history;
pub mod metrics;
pub mod resample;
pub mod stress;

mod sum;

// 调用方保证端点有限且比例在闭区间内。差值溢出时改用凸组合。
fn blend(a: f64, b: f64, fraction: f64) -> f64 {
    let delta = b - a;
    if fraction == 0.5 {
        a.midpoint(b)
    } else if !delta.is_finite() {
        a * (1. - fraction) + b * fraction
    } else if fraction < 0.5 {
        delta.mul_add(fraction, a)
    } else {
        (-delta).mul_add(1. - fraction, b)
    }
}
