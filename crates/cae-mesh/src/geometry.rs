//! 曲面与体单元共用的坐标读取、向量运算和稳健定向判定。
use crate::{MeshError, Point, Tet};

#[inline]
pub(super) fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(super) fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(super) fn largest(a: Point) -> f64 {
    a.into_iter().map(f64::abs).fold(0., f64::max)
}

#[inline]
pub(super) fn norm(a: Point) -> f64 {
    let squared = dot(a, a);
    if squared.is_normal() {
        return squared.sqrt();
    }
    // 极薄单元的面法向仍可表示，但直接平方可能下溢。
    let scale = largest(a);
    if scale == 0.0 {
        return 0.0;
    }
    let unit = a.map(|x| x / scale);
    scale * dot(unit, unit).sqrt()
}

#[inline]
pub(super) fn vertices(points: &[Point], cell: Tet, index: usize) -> Result<[Point; 4], MeshError> {
    checked_vertices(points, cell, |node| MeshError::MissingNode {
        cell: index,
        node,
    })
}

#[inline]
pub(super) fn checked_vertices<const N: usize>(
    points: &[Point],
    cell: [u32; N],
    missing: impl Fn(u32) -> MeshError,
) -> Result<[Point; N], MeshError> {
    let mut result = [[0.0; 3]; N];
    for (slot, node) in result.iter_mut().zip(cell) {
        *slot = *points.get(node as usize).ok_or_else(|| missing(node))?;
        if !slot.iter().all(|x| x.is_finite()) {
            return Err(MeshError::NonFinitePoint {
                node: node as usize,
            });
        }
    }
    Ok(result)
}

// 用同一尺度归一化三条边，避免有向体积随长度的三次方溢出。
#[inline]
pub(super) fn positive_edges(
    [o, a, b, c]: [Point; 4],
    cell: usize,
) -> Result<[Point; 3], MeshError> {
    let edges = [sub(a, o), sub(b, o), sub(c, o)];
    let scale = edges.map(largest).into_iter().fold(0.0, f64::max);
    if !scale.is_finite() {
        return Err(MeshError::NumericRange);
    }
    if scale == 0.0 {
        return Err(MeshError::InvalidTet { cell });
    }
    let [a, b, c] = if scale == 1. {
        edges
    } else {
        edges.map(|edge| edge.map(|x| x / scale))
    };
    let det = dot(a, cross(b, c));
    // 公共尺度除法可能让原本共面或反向的边产生正余量。接近消去时
    // 用原始边判向，区分几何无效与正向体积在质量计算中无法表示。
    if det.abs() <= 256. * f64::EPSILON {
        if scaled_orientation(edges)? <= 0.0 {
            return Err(MeshError::InvalidTet { cell });
        }
        if det <= 0.0 {
            return Err(MeshError::NumericRange);
        }
    } else if det < 0.0 {
        return Err(MeshError::InvalidTet { cell });
    }
    Ok([a, b, c])
}

pub(super) fn validate_cell(points: &[Point], cell: Tet, index: usize) -> Result<(), MeshError> {
    indexed_determinant(points, cell, index).map(|_| ())
}

#[inline]
pub(super) fn indexed_determinant(
    points: &[Point],
    nodes: Tet,
    cell: usize,
) -> Result<(f64, i32), MeshError> {
    // 四点的每个分量都进入行列式。非有限输入不能产生有限的直接结果，
    // 缩放分支也会拒绝非有限边。失败时按节点顺序复查，保留最早的输入错误。
    let corners = match nodes.map(|id| points.get(id as usize)) {
        [Some(&o), Some(&a), Some(&b), Some(&c)] => [o, a, b, c],
        _ => recheck_vertices(points, nodes, cell)?,
    };
    cell_determinant(corners, cell).or_else(|error| {
        recheck_vertices(points, nodes, cell)?;
        Err(error)
    })
}

// 错误路径单独展开节点校验，避免增加逐单元求值的指令量。
#[cold]
fn recheck_vertices(points: &[Point], nodes: Tet, cell: usize) -> Result<[Point; 4], MeshError> {
    vertices(points, nodes, cell)
}

#[inline]
pub(super) fn cell_determinant(
    [origin, a, b, c]: [Point; 4],
    cell: usize,
) -> Result<(f64, i32), MeshError> {
    let edges = [sub(a, origin), sub(b, origin), sub(c, origin)];
    // 可靠的直接行列式已排除重复顶点，近消去时才需要显式比较。
    if let Some(det) = direct_determinant(edges) {
        return if det > 0. {
            Ok((det, 0))
        } else {
            Err(MeshError::InvalidTet { cell })
        };
    }
    scaled_cell_determinant([a, b, c], edges, cell)
}

pub(super) fn scaled_cell_determinant(
    [a, b, c]: [Point; 3],
    edges: [Point; 3],
    cell: usize,
) -> Result<(f64, i32), MeshError> {
    // 重复顶点的行列式在浮点消去后可能残留微小正值。
    if a == b || a == c || b == c {
        return Err(MeshError::InvalidTet { cell });
    }
    let determinant = scaled_fallback(edges)?;
    if determinant.0 <= 0.0 {
        return Err(MeshError::InvalidTet { cell });
    }
    Ok(determinant)
}

pub(super) fn scaled_orientation(edges: [Point; 3]) -> Result<f64, MeshError> {
    Ok(scaled_determinant(edges)?.0)
}

// 直接构造正规二次幂。powi 允许有舍入误差，会破坏共面判定依赖的精确缩放。
pub(super) fn binary_scale(exponent: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&exponent));
    f64::from_bits(((exponent + 1023) as u64) << 52)
}

// 二次幂的倒数仍能精确表示。最大指数对应次正规倒数。
pub(super) fn inverse_scale(shift: i32) -> f64 {
    if shift == 1023 {
        f64::MIN_POSITIVE * 0.5
    } else {
        binary_scale(-shift)
    }
}

// 次正规数沿用最小正规尺度，零分量不影响行列式。
pub(super) fn binary_exponent(value: f64) -> i32 {
    ((value.max(f64::MIN_POSITIVE).to_bits() >> 52) as i32) - 1023
}

// 分段还原尺度，避免二次幂本身先超出正规数范围。
pub(super) fn rescale(mut value: f64, mut exponent: i32) -> f64 {
    while exponent > 1023 {
        value *= binary_scale(1023);
        exponent -= 1023;
    }
    while exponent < -1022 {
        value *= binary_scale(-1022);
        exponent += 1022;
    }
    value * binary_scale(exponent)
}

// 返回行列式的有效值与二进制指数。仅判断方向时可以忽略指数。
#[inline]
fn scaled_determinant(original: [Point; 3]) -> Result<(f64, i32), MeshError> {
    if let Some(det) = direct_determinant(original) {
        return Ok((det, 0));
    }
    scaled_fallback(original)
}

#[inline]
pub(super) fn direct_determinant(original: [Point; 3]) -> Option<f64> {
    // 常用尺度下直接计算。所有三次积都不会溢出，且判定界限为正规数。
    // 上界取最大边分量的三次方，覆盖按轴归一化时三个二次幂的乘积。
    let [a, b, c] = original;
    let max = a[0]
        .abs()
        .max(b[0].abs())
        .max(c[0].abs())
        .max(a[1].abs().max(b[1].abs()).max(c[1].abs()))
        .max(a[2].abs().max(b[2].abs()).max(c[2].abs()));
    if (binary_scale(-300)..=binary_scale(300)).contains(&max) {
        let det = dot(a, cross(b, c));
        if det.abs() > 256. * f64::EPSILON * max * max * max {
            return Some(det);
        }
    }
    None
}

fn scaled_fallback(original: [Point; 3]) -> Result<(f64, i32), MeshError> {
    if original.iter().flatten().any(|x| !x.is_finite()) {
        return Err(MeshError::NumericRange);
    }
    let mut edges = original;
    let mut exponent = 0;
    for axis in 0..3 {
        let largest = edges.iter().map(|e| e[axis].abs()).fold(0., f64::max);
        let shift = binary_exponent(largest);
        let inverse = inverse_scale(shift);
        exponent += shift;
        for edge in &mut edges {
            edge[axis] *= inverse;
        }
    }
    let [a, b, c] = edges;
    let det = dot(a, cross(b, c));
    // 缩放后各分量绝对值小于 2，六项绝对值之和小于 48。
    // 乘法和加减最多五次舍入，接近消去区间时保留各项的舍入余量。
    if det.abs() > 256. * f64::EPSILON {
        return Ok((det, exponent));
    }
    Ok(near_singular(original))
}

// 接近消去时按六个三次积的尺度对齐。整行或整列缩放会在极大剪切下
// 抹去短分量，即使它参与的乘积是唯一的非零项。
#[cold]
fn near_singular([a, b, c]: [Point; 3]) -> (f64, i32) {
    let mut terms = [([0.; 3], 0); 6];
    let mut count = 0;
    for [i, j, k] in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        for factors in [[a[i], b[j], c[k]], [-a[i], b[k], c[j]]] {
            if factors.contains(&0.) {
                continue;
            }
            let mut exponent = 0;
            let normalized = factors.map(|value| {
                let shift = if value.is_normal() {
                    binary_exponent(value.abs())
                } else {
                    binary_exponent(value.abs() * binary_scale(54)) - 54
                };
                exponent += shift;
                rescale(value, -shift)
            });
            terms[count] = (normalized, exponent);
            count += 1;
        }
    }
    // 每项三个 53 位因子，最低有效位至多比该项指数低 156 位。
    // 相邻指数差超过 256 位时，低组不影响高组非零结果的方向和有效精度。
    // 若高组完全相消，继续计算下一组，避免低组在对齐时下溢。
    let terms = &mut terms[..count];
    terms.sort_unstable_by_key(|t| t.1);
    while count > 0 {
        let mut start = count - 1;
        while start > 0 && terms[start].1 - terms[start - 1].1 <= 256 {
            start -= 1;
        }
        // 六项最多跨越 5 × 256 位。将最高指数对齐到 640 后，
        // 最低位不低于 -796，所有乘积和余项都在正规数范围内。
        let exponent = terms[count - 1].1 - 640;
        let mut parts = [0.; 24];
        let mut len = 0;
        for &([x, y, z], shift) in &terms[start..count] {
            let z = z * binary_scale(shift - exponent);
            let product = x * y;
            for factor in [x.mul_add(y, -product), product] {
                let term = factor * z;
                len = add_component(&mut parts, len, factor.mul_add(z, -term));
                len = add_component(&mut parts, len, term);
            }
        }
        let det = parts[..len].iter().sum::<f64>();
        if det != 0. {
            return (det, exponent);
        }
        count = start;
    }
    (0., 0)
}

pub(super) fn two_sum(sum: f64, value: f64) -> (f64, f64) {
    let next = sum + value;
    let rounded = next - sum;
    (next, (sum - (next - rounded)) + (value - rounded))
}

// TwoSum 将本次求和的低位留在原位，高位继续与下一项相加。
pub(super) fn add_component(parts: &mut [f64], len: usize, mut sum: f64) -> usize {
    let mut write = 0;
    for read in 0..len {
        let (next, low) = two_sum(sum, parts[read]);
        if low != 0. {
            parts[write] = low;
            write += 1;
        }
        sum = next;
    }
    if sum != 0. || write == 0 {
        parts[write] = sum;
        write += 1;
    }
    write
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_cell_matches_duplicate_first_evaluation() {
        let iterations = crate::workload_size(500, 12);
        let mut state = 72_u64;
        for shift in [-900, -300, -10, 0, 10, 300, 900] {
            let scale = binary_scale(shift);
            for iteration in 0..iterations {
                let mut corners: [Point; 4] = std::array::from_fn(|_| {
                    std::array::from_fn(|_| {
                        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                        ((state >> 32) as f64 / 4294967296. - 0.5) * scale
                    })
                });
                if iteration % 3 == 0 {
                    corners[3] = corners[1 + iteration % 2];
                }
                let [o, a, b, c] = corners;
                let expected = if a == b || a == c || b == c {
                    Err(MeshError::InvalidTet { cell: 7 })
                } else {
                    scaled_determinant([sub(a, o), sub(b, o), sub(c, o)]).and_then(|d| {
                        if d.0 <= 0. {
                            Err(MeshError::InvalidTet { cell: 7 })
                        } else {
                            Ok(d)
                        }
                    })
                };
                let bits = |result: Result<(f64, i32), MeshError>| {
                    result.map(|(value, exponent)| (value.to_bits(), exponent))
                };
                assert_eq!(bits(cell_determinant(corners, 7)), bits(expected));
            }
        }
    }
}
