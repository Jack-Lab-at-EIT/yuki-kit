//! 三阶互协方差矩阵的正交拟合。单侧 Jacobi 旋转保留薄结构的短轴。
use super::{Error, Mode, Vector, dot};

type Matrix = [Vector; 3];

pub(super) fn cross([x, y, z]: Vector, [a, b, c]: Vector) -> Vector {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn rotate_columns(matrix: &mut Matrix, i: usize, j: usize, c: f64, s: f64) {
    for row in matrix {
        let (a, b) = (row[i], row[j]);
        row[i] = c * a - s * b;
        row[j] = s * a + c * b;
    }
}

fn column(m: Matrix, i: usize) -> Vector {
    m.map(|row| row[i])
}

fn basis(a: Vector, b: Vector) -> Matrix {
    let unit = |v: Vector| {
        let norm = dot(v, v).sqrt();
        v.map(|x| x / norm)
    };
    let x = unit(a);
    let z = unit(cross(x, b));
    [x, cross(z, x), z]
}

// 矩阵按变形坐标乘原坐标的转置累加。对角化后 M V = U Σ。
// 用两组最长的轴补成右手基，避免平面内拟合需要除以第三个奇异值。
pub(super) fn solve(mut m: Matrix, max: f64, mode: Mode) -> Result<Matrix, Error> {
    for x in m.iter_mut().flatten() {
        *x /= max;
    }
    let mut v = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let mut converged = false;
    for _ in 0..24 {
        let mut changed = false;
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            let (a, b) = (column(m, i), column(m, j));
            let (aa, bb, ab) = (dot(a, a), dot(b, b), dot(a, b));
            if ab.abs() <= 8. * f64::EPSILON * aa.sqrt() * bb.sqrt() || aa == 0. || bb == 0. {
                continue;
            }
            let d = (bb - aa) * 0.5;
            // 矩阵已按最大分量归一化。平方和为正规数时直接开方，
            // 两列都很小时沿用 hypot，避免平方下溢丢失旋转角。
            let squared = d * d + ab * ab;
            let length = if squared.is_normal() {
                squared.sqrt()
            } else {
                d.hypot(ab)
            };
            let t = ab / (d + length.copysign(d));
            let c = (1. + t * t).sqrt().recip();
            rotate_columns(&mut m, i, j, c, t * c);
            rotate_columns(&mut v, i, j, c, t * c);
            changed = true;
        }
        if !changed {
            converged = true;
            break;
        }
    }
    if !converged {
        return Err(Error::NoConvergence);
    }
    let lengths = [0, 1, 2].map(|i| {
        let col = column(m, i);
        dot(col, col).sqrt()
    });
    let mut order = [0, 1, 2];
    order.sort_unstable_by(|&a, &b| lengths[b].total_cmp(&lengths[a]));
    let [i, j, k] = order;
    let norm = dot(lengths, lengths).sqrt();
    let tol = 1e-14;
    if lengths[j] <= tol * norm {
        return Err(Error::Degenerate);
    }
    let u = basis(column(m, i), column(m, j));
    let v = basis(column(v, i), column(v, j));
    // 相似拟合要求完整三维支撑。刚体模式允许平面，此时法向由右手系决定。
    let volume = lengths[i] * lengths[j] * lengths[k];
    if mode == Mode::Similarity && volume <= tol * norm * norm * norm {
        return Err(Error::Degenerate);
    }
    // 每次 Jacobi 旋转保持行列式符号，直接在正交化后的列上判断方向。
    if lengths[k] > tol * norm && dot(m[0], cross(m[1], m[2])) < 0. {
        return Err(Error::Reflection);
    }
    Ok(std::array::from_fn(|r| {
        std::array::from_fn(|c| dot(column(u, r), column(v, c)))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_correlated_columns_still_converge_before_rank_check() {
        // 两个短列的内积可表示，但其平方已下溢。
        let e = 1e-98;
        let matrix = [[e, e, 0.], [0., e, 0.], [0., 0., 1.]];
        assert_eq!(solve(matrix, 1., Mode::Similarity), Err(Error::Degenerate));
    }
}
