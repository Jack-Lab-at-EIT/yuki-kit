//! 独立的 CAE 结果后处理。所有坐标、位移、时间、应力和配对标量均使用调用方提供的一致单位。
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
pub mod history;
pub mod metrics;
pub mod stress;

mod sum;
