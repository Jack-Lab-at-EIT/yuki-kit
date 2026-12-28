//! 复用三角面积在节点和面之间传递标量。

use crate::{
    Face, MeshError, Point, binary_exponent, binary_scale, checked_vertices, largest, norm, sub,
};

/// 借用三角面索引，按输入顺序缓存各面面积。移动节点后须重新构造。
#[derive(Debug)]
pub struct SurfaceWeights<'a> {
    faces: &'a [Face],
    point_count: usize,
    areas: Vec<f64>,
}

impl<'a> SurfaceWeights<'a> {
    /// 计算无向面积，只检查面引用的节点。允许空面集，重复的面各自贡献一次。
    /// 如需核对拓扑，可另用 [super::neighbours]。
    ///
    /// # Errors
    /// 节点越界、引用非有限坐标、重复节点、共线或计算超出数值范围时返回错误。
    pub fn new(points: &[Point], faces: &'a [Face]) -> Result<Self, MeshError> {
        let mut areas = Vec::with_capacity(faces.len());
        for (triangle, &face) in faces.iter().enumerate() {
            let mut vertices = checked_vertices(points, face, |node| {
                MeshError::MissingTriangleNode { triangle, node }
            })?;
            // 轴对齐直角的两条直角边各有一个非零分量，叉积只需一个乘积。
            if let Some(area) = axis_area(vertices) {
                areas.push(area);
                continue;
            }
            // 以最长边的对顶点为原点，避免从远点观察时短边两端舍入到同一坐标。
            // 用最大坐标差估计边长；先排序使等长时也不依赖输入绕序。
            let less = |a: &Point, b: &Point| {
                // 已检查有限性。首坐标相等时仍用全序区分带符号的零。
                if a[0] != b[0] {
                    return a[0] < b[0];
                }
                a[0].total_cmp(&b[0])
                    .then_with(|| a[1].total_cmp(&b[1]))
                    .then_with(|| a[2].total_cmp(&b[2]))
                    .is_lt()
            };
            if less(&vertices[1], &vertices[0]) {
                vertices.swap(0, 1);
            }
            if less(&vertices[2], &vertices[1]) {
                vertices.swap(1, 2);
            }
            if less(&vertices[1], &vertices[0]) {
                vertices.swap(0, 1);
            }
            let [a, b, c] = vertices;
            let ab = sub(b, a);
            let ac = sub(c, a);
            let bc = sub(c, b);
            let (u, v) = if largest(ab) >= largest(ac).max(largest(bc)) {
                (ac, bc)
            } else if largest(ac) >= largest(bc) {
                (ab, bc)
            } else {
                (ab, ac)
            };
            let area = triangle_area(u, v)?;
            if area == 0. {
                return Err(MeshError::InvalidTriangle { triangle });
            }
            areas.push(area);
        }
        Ok(Self {
            faces,
            point_count: points.len(),
            areas,
        })
    }

    /// 复用按面排列的无向面积，接管缓冲区。允许空面集、重复面及孤立节点。
    /// 调用方负责面积与几何的一致性，本入口不读取坐标。
    ///
    /// # Errors
    /// 先检查面积个数、节点数能否表示为双列投影缓冲区长度，再逐面检查节点范围、三个编号互异以及面积为正且有限。
    pub fn from_areas(
        point_count: usize,
        faces: &'a [Face],
        areas: Vec<f64>,
    ) -> Result<Self, MeshError> {
        check_length(faces.len(), areas.len())?;
        std::alloc::Layout::array::<[FieldSum; 2]>(point_count)
            .map_err(|_| MeshError::NumericRange)?;
        for (triangle, (&face, &area)) in faces.iter().zip(&areas).enumerate() {
            let [a, b, c] = face;
            if a.max(b).max(c) as usize >= point_count {
                for node in face {
                    if node as usize >= point_count {
                        return Err(MeshError::MissingTriangleNode { triangle, node });
                    }
                }
            }
            if (a == b) | (a == c) | (b == c) | !(area > 0. && area.is_finite()) {
                return Err(MeshError::InvalidTriangle { triangle });
            }
        }
        Ok(Self {
            faces,
            point_count,
            areas,
        })
    }

    /// 各面面积，单位为输入长度单位的平方。
    pub fn areas(&self) -> &[f64] {
        &self.areas
    }

    /// 将每个面的面积均分给三个节点，孤立节点分得零。
    ///
    /// # Errors
    /// 单份面积下溢至零或节点分摊总量溢出时返回 [MeshError::NumericRange]。
    pub fn point_areas(&self) -> Result<Vec<f64>, MeshError> {
        let mut shares = vec![0.; self.point_count];
        for (face, &area) in self.faces.iter().zip(&self.areas) {
            let share = area / 3.;
            if share == 0. {
                return Err(MeshError::NumericRange);
            }
            // 三个角的错误相同，合并检查避免每次累加后都分支。
            let mut valid = true;
            for &node in face {
                let amount = &mut shares[node as usize];
                *amount += share;
                valid &= amount.is_finite();
            }
            if !valid {
                return Err(MeshError::NumericRange);
            }
        }
        Ok(shares)
    }

    /// 将每面一个标量按面积加权平均到节点。跳过非有限面值，无贡献的节点返回 NaN。
    ///
    /// # Errors
    /// 字段长度不等于面数，或参与平均的面积总和溢出时返回错误。
    pub fn average_to_points(&self, values: &[f64]) -> Result<Vec<f64>, MeshError> {
        check_length(self.faces.len(), values.len())?;
        // 从首个有效面开始。全缺测时只分配输出，省去逐节点补偿量。
        let Some(first) = values.iter().position(|x| x.is_finite()) else {
            return Ok(vec![f64::NAN; self.point_count]);
        };
        let mut result = vec![0.; self.point_count];
        let mut sums = vec![FieldSum::default(); self.point_count];
        let faces = &self.faces[first..];
        let values = &values[first..];
        let areas = &self.areas[first..];
        // 面积、非零面值的指数绝对值上限 A、V 满足 2A + V ≤ 832。
        // 至多 2⁶⁴ 项，节点归一化因子在 [2⁻⁽ᴬ⁺⁶⁷⁾, 2ᴬ⁻³]。
        // 缩放后乘积与余项都是 2⁻¹⁰⁰³ 的整数倍，乘积绝对值和小于 2⁸⁹⁵。
        // 省去共同的二次幂不会改变舍入，分子分母可在同一轮按面序累加。
        let regular =
            |x: f64, limit: i32| (x >= binary_scale(-limit)) & (x < binary_scale(limit + 1));
        let direct = |limit| {
            all_match(values, |x| {
                !x.is_finite() | (x == 0.) | regular(x.abs(), limit)
            })
        };
        if direct(432) && all_match(areas, |a| regular(a, 200))
            || direct(704) && all_match(areas, |a| regular(a, 64))
        {
            for ((face, &area), &value) in faces.iter().zip(areas).zip(values) {
                if !value.is_finite() {
                    continue;
                }
                let product = FieldSum::direct_product(value, area);
                for &node in face {
                    result[node as usize] += area;
                    sums[node as usize].accumulate(product);
                }
            }
            for (weight, sum) in result.iter_mut().zip(&sums) {
                *weight = if *weight == 0. {
                    f64::NAN
                } else {
                    (sum.sum + sum.correction) / *weight
                };
            }
            return Ok(result);
        }
        let valid = faces
            .iter()
            .zip(areas)
            .zip(values)
            .filter(|(_, value)| value.is_finite());
        for ((face, &area), _) in valid.clone() {
            for &node in face {
                result[node as usize] += area;
            }
        }
        for ((face, &area), &value) in valid {
            let ids = face.map(|i| i as usize);
            let [a, b, c] = ids.map(|i| result[i]);
            if same_scale(a, b, c) {
                let term = FieldSum::product(value, area, a, FieldSum::factor(area, a)?);
                for i in ids {
                    sums[i].accumulate(term);
                }
            } else {
                for i in ids {
                    sums[i].add(value, area, result[i])?;
                }
            }
        }
        // 体网格常有大量内部点，仅在有贡献时读取对应的补偿和。
        for (i, weight) in result.iter_mut().enumerate() {
            *weight = if *weight == 0. {
                f64::NAN
            } else {
                sums[i].value(*weight, 1.)
            };
        }
        Ok(result)
    }

    /// 将多个面字段投影到节点。输出按输入字段顺序排列，每个字段独立跳过非有限值。
    /// 每列的结果与单独调用 [Self::average_to_points] 相同。空输入返回空列表。
    /// 每两个字段可共用一次面积累加，除输出外最多使用每节点 32 字节的补偿和。
    ///
    /// # Errors
    /// 按字段顺序报告首个 [Self::average_to_points] 错误，不返回部分结果。
    pub fn average_fields_to_points(&self, fields: &[&[f64]]) -> Result<Vec<Vec<f64>>, MeshError> {
        // 若节点多于所有面角，避免为大量孤立点同时分配两列补偿和。
        let pairable =
            !self.faces.is_empty() && self.point_count <= self.faces.len().saturating_mul(3);
        let complete = |values: &&[f64]| {
            // 分块检查，遇缺测时尽早退回逐列计算，保持各列的有效面积独立。
            values.len() == self.faces.len() && all_match(values, f64::is_finite)
        };
        let mut result = Vec::with_capacity(fields.len());
        for pair in fields.chunks(2) {
            if let &[a, b] = pair
                && pairable
                && pair.iter().all(complete)
            {
                result.extend(self.project_pair(a, b)?);
            } else {
                for values in pair {
                    result.push(self.average_to_points(values)?);
                }
            }
        }
        Ok(result)
    }

    fn project_pair(&self, a: &[f64], b: &[f64]) -> Result<[Vec<f64>; 2], MeshError> {
        let mut totals = vec![0.; self.point_count];
        for (face, &area) in self.faces.iter().zip(&self.areas) {
            for &node in face {
                totals[node as usize] += area;
            }
        }
        let mut sums = vec![[FieldSum::default(); 2]; self.point_count];
        for (((face, &area), &x), &y) in self.faces.iter().zip(&self.areas).zip(a).zip(b) {
            let ids = face.map(|i| i as usize);
            let [ta, tb, tc] = ids.map(|i| totals[i]);
            if same_scale(ta, tb, tc) {
                let factor = FieldSum::factor(area, ta)?;
                let left = FieldSum::product(x, area, ta, factor);
                let right = FieldSum::product(y, area, ta, factor);
                for i in ids {
                    sums[i][0].accumulate(left);
                    sums[i][1].accumulate(right);
                }
            } else {
                for i in ids {
                    let total = totals[i];
                    let factor = FieldSum::factor(area, total)?;
                    let [sx, sy] = &mut sums[i];
                    sx.add_scaled(x, area, total, factor);
                    sy.add_scaled(y, area, total, factor);
                }
            }
        }
        let mut other = vec![0.; self.point_count];
        for ((weight, out), [sx, sy]) in totals.iter_mut().zip(&mut other).zip(sums.iter()) {
            if *weight == 0. {
                *weight = f64::NAN;
                *out = f64::NAN;
            } else {
                *out = sy.value(*weight, 1.);
                *weight = sx.value(*weight, 1.);
            }
        }
        Ok([totals, other])
    }

    /// 对逐节点线性标量场求面积平均。含非有限节点值的面整面跳过，无贡献时返回 None。
    ///
    /// # Errors
    /// 字段长度不等于节点数，或参与平均的面积总和溢出时返回错误。
    pub fn mean(&self, values: &[f64]) -> Result<Option<f64>, MeshError> {
        check_length(self.point_count, values.len())?;
        // 完整字段可直接累加缓存面积。若节点数超过面角数，逐面检查可少读孤立点。
        let complete = self.point_count <= self.faces.len().saturating_mul(3)
            && all_match(values, f64::is_finite);
        let valid = self
            .faces
            .iter()
            .zip(&self.areas)
            .filter_map(|(face, &area)| {
                let v = face.map(|node| values[node as usize]);
                (complete || v.iter().fold(true, |ok, x| ok & x.is_finite())).then_some((area, v))
            });
        let weight = if complete {
            self.areas.iter().sum::<f64>()
        } else {
            valid.clone().map(|(area, _)| area).sum::<f64>()
        };
        if weight == 0. {
            return Ok(None);
        }
        let mut sum = FieldSum::default();
        for (area, v) in valid {
            // 三个节点分别贡献面积的三分之一。最后再除以三，避免面内
            // 均值提前舍入，丢失跨面相消后仍应保留的小项。
            let factor = FieldSum::factor(area, weight)?;
            for value in v {
                sum.add_scaled(value, area, weight, factor);
            }
        }
        Ok(Some(sum.value(weight, 3.)))
    }
}

// 入射总面积为正，归一化只取其二进制指数。三者高 12 位相同即可共用
// 乘积和余项，最后仍按各自总面积求值。全为无穷时由 factor 报错。
fn same_scale(a: f64, b: f64, c: f64) -> bool {
    ((a.to_bits() ^ b.to_bits()) | (a.to_bits() ^ c.to_bits())) >> 52 == 0
}

fn all_match(values: &[f64], test: impl Fn(f64) -> bool) -> bool {
    values
        .chunks(128)
        .all(|block| block.iter().fold(true, |ok, &x| ok & test(x)))
}

fn check_length(expected: usize, actual: usize) -> Result<(), MeshError> {
    if expected == actual {
        Ok(())
    } else {
        Err(MeshError::FieldLength { expected, actual })
    }
}

// 权重按总面积的二次幂缩放，使三次累加的总权重不超过 3/4，避免与大场值相乘时溢出。
// TwoSum 补偿保留异号大数之间的小贡献。每节点仅需两个累加量。
#[derive(Clone, Copy, Default)]
struct FieldSum {
    sum: f64,
    correction: f64,
}

impl FieldSum {
    fn normalized(area: f64, total: f64) -> f64 {
        let inverse = crate::inverse_scale(binary_exponent(total));
        area * inverse * 0.125
    }

    fn factor(area: f64, total: f64) -> Result<f64, MeshError> {
        if !total.is_finite() {
            return Err(MeshError::NumericRange);
        }
        Ok(Self::normalized(area, total))
    }

    fn add(&mut self, value: f64, area: f64, total: f64) -> Result<(), MeshError> {
        self.add_scaled(value, area, total, Self::factor(area, total)?);
        Ok(())
    }

    fn add_scaled(&mut self, value: f64, area: f64, total: f64, factor: f64) {
        self.accumulate(Self::product(value, area, total, factor));
    }

    fn product(value: f64, area: f64, total: f64, factor: f64) -> (f64, f64) {
        // 面积跨越数百个数量级时，先作比值可能下溢，但乘上场值后仍可表示。
        if factor < f64::MIN_POSITIVE {
            let product = area * value;
            let term = if product.is_finite() {
                Self::normalized(product, total)
            } else {
                Self::normalized(value, total) * area
            };
            (term, 0.)
        } else {
            Self::direct_product(value, factor)
        }
    }

    fn direct_product(value: f64, factor: f64) -> (f64, f64) {
        let term = value * factor;
        (term, value.mul_add(factor, -term))
    }

    fn accumulate(&mut self, (term, residual): (f64, f64)) {
        let next = self.sum + term;
        // TwoSum 复原两项相加时各自舍去的低位，不必按绝对值排序。
        let rounded = next - self.sum;
        let error = (self.sum - (next - rounded)) + (term - rounded);
        self.correction += error + residual;
        self.sum = next;
    }

    fn value(self, total: f64, samples: f64) -> f64 {
        ((self.sum + self.correction) / (Self::normalized(total, total) * samples))
            .clamp(f64::MIN, f64::MAX)
    }
}

fn axis_area([a, b, c]: [Point; 3]) -> Option<f64> {
    let (i, j) = if a[2] == b[2] && b[2] == c[2] {
        (0, 1)
    } else if a[0] == b[0] && b[0] == c[0] {
        (1, 2)
    } else if a[1] == b[1] && b[1] == c[1] {
        (2, 0)
    } else {
        return None;
    };
    // 同一对顶点若在两个轴上都重合，则该面退化，交给原路径诊断。
    let side = |k: usize| {
        if a[k] == b[k] {
            Some((0, c[k] - a[k]))
        } else if a[k] == c[k] {
            Some((1, b[k] - a[k]))
        } else if b[k] == c[k] {
            Some((2, b[k] - a[k]))
        } else {
            None
        }
    };
    let (x, dx) = side(i)?;
    let (y, dy) = side(j)?;
    if x == y {
        return None;
    }
    let product = dx * dy;
    let squared = product * product;
    squared.is_normal().then(|| squared.sqrt() * 0.5)
}

fn area_normal(u: Point, v: Point) -> Point {
    // 对近乎平行的边，两个乘积的舍入可能抹去整个叉积分量。
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let p = u[k] * v[j];
        u[j].mul_add(v[k], -p) - u[k].mul_add(v[j], -p)
    })
}

fn triangle_area(u: Point, v: Point) -> Result<f64, MeshError> {
    let magnitude = |normal: Point| {
        if normal.iter().all(|v| v.is_finite()) {
            norm(normal)
        } else {
            f64::INFINITY
        }
    };
    let mut area = magnitude(area_normal(u, v)) * 0.5;
    if !area.is_finite() {
        // 叉积是面积的两倍，可能比最终结果先溢出。只缩小较长边以保留短边的低位。
        let (long, short) = if largest(u) >= largest(v) {
            (u, v)
        } else {
            (v, u)
        };
        area = magnitude(area_normal(long.map(|x| x * 0.25), short)) * 2.;
    }
    if !area.is_finite() {
        return Err(MeshError::NumericRange);
    }
    if area == 0. {
        // 叉积的三个分量分别等于以坐标轴为第三行的行列式。
        // 只在面积消失时复核，区分共线和两个极短边相乘下溢。
        for axis in 0..3 {
            let mut basis = [0.; 3];
            basis[axis] = 1.;
            if crate::scaled_orientation([u, v, basis])? != 0. {
                return Err(MeshError::NumericRange);
            }
        }
    }
    Ok(area)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 右手系，坐标单位 mm。共享 x 轴上的边，两面面积分别为 1、3 mm²。
    const POINTS: [Point; 5] = [[0.; 3], [2., 0., 0.], [0., 1., 0.], [0., 0., 3.], [5.; 3]];
    const FACES: [Face; 2] = [[0, 1, 2], [1, 0, 3]];

    #[test]
    fn supplied_areas_keep_face_order_and_missing_samples() -> Result<(), MeshError> {
        let faces = [FACES[0], FACES[1], FACES[0], FACES[1]];
        let areas = vec![1., 3., 1., 3.];
        let storage = areas.as_ptr();
        let weights = SurfaceWeights::from_areas(5, &faces, areas)?;
        assert_eq!(weights.areas().as_ptr(), storage);
        assert_eq!(
            weights.point_areas()?,
            SurfaceWeights::new(&POINTS, &faces)?.point_areas()?
        );
        let projected = weights.average_to_points(&[2., f64::NAN, f64::NEG_INFINITY, 6.])?;
        assert_eq!(&projected[..4], &[5., 5., 2., 6.]);
        assert!(projected[4].is_nan());
        let equal = SurfaceWeights::from_areas(5, &faces, vec![1.; 4])?;
        let cancelled = equal.average_to_points(&[1e18, f64::NAN, 3., -1e18])?;
        assert_eq!(&cancelled[..2], &[1., 1.]);
        let empty = SurfaceWeights::from_areas(1, &[], vec![])?;
        assert!(empty.average_to_points(&[])?[0].is_nan());
        Ok(())
    }

    #[test]
    fn supplied_areas_validate_shape_before_faces() {
        assert_eq!(
            SurfaceWeights::from_areas(usize::MAX, &[], vec![]).err(),
            Some(MeshError::NumericRange)
        );
        let build = |face, areas| SurfaceWeights::from_areas(4, &[FACES[0], face], areas).err();
        assert_eq!(
            build([9, 8, 9], vec![]),
            Some(MeshError::FieldLength {
                expected: 2,
                actual: 0
            })
        );
        assert_eq!(
            build([9, 8, 9], vec![1., 0.]),
            Some(MeshError::MissingTriangleNode {
                triangle: 1,
                node: 9
            })
        );
        for (face, area) in [
            ([0, 1, 0], 1.),
            (FACES[1], 0.),
            (FACES[1], -1.),
            (FACES[1], f64::NAN),
            (FACES[1], f64::INFINITY),
        ] {
            assert_eq!(
                build(face, vec![1., area]),
                Some(MeshError::InvalidTriangle { triangle: 1 })
            );
        }
        assert_eq!(
            build([4, 1, 2], vec![0., 1.]),
            Some(MeshError::InvalidTriangle { triangle: 0 })
        );
    }

    #[test]
    fn axis_aligned_areas_preserve_winding_and_reject_coincident_vertices() -> Result<(), MeshError>
    {
        let faces = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for axis in 0..3 {
            let mut points = [[-1.; 3]; 3];
            points[1][axis] = 2.;
            points[2][(axis + 1) % 3] = -5.;
            assert_eq!(SurfaceWeights::new(&points, &faces)?.areas(), &[6.; 6]);
            points[2] = points[1];
            assert_eq!(
                SurfaceWeights::new(&points, &faces).err(),
                Some(MeshError::InvalidTriangle { triangle: 0 })
            );
        }
        Ok(())
    }

    #[test]
    fn shares_conserve_area_and_project_piecewise_fields() -> Result<(), MeshError> {
        let weights = SurfaceWeights::new(&POINTS, &FACES)?;
        assert_eq!(weights.areas(), [1., 3.]);
        let shares = weights.point_areas()?;
        assert_eq!(shares, [4. / 3., 4. / 3., 1. / 3., 1., 0.]);
        assert_eq!(shares.iter().sum::<f64>(), 4.);
        let values = weights.average_to_points(&[2., 10.])?;
        assert_eq!(&values[..4], &[8., 8., 2., 10.]);
        assert!(values[4].is_nan());
        assert_eq!(weights.mean(&[0., 0., 6., 30., 42.])?, Some(8.));
        Ok(())
    }

    #[test]
    fn shared_exponent_preserves_each_nodes_denominator() -> Result<(), MeshError> {
        // 首面面积为 1，三个角分别另接面积 1、1.5、2 的面。
        // 三个总面积的二进制指数相同，但除数不同。
        let points = [
            [0.; 3],
            [2., 0., 0.],
            [0., 1., 0.],
            [-2., 0., 0.],
            [0., -1., 0.],
            [2., 3., 0.],
            [2., 0., 1.],
            [0., 1., 2.],
            [2., 1., 0.],
        ];
        let faces = [[0, 1, 2], [0, 3, 4], [1, 5, 6], [2, 7, 8]];
        let weights = SurfaceWeights::new(&points, &faces)?;
        let field = [30., 0., 0., 0.];
        let other = [-15., 0., 0., 0.];
        let single = weights.average_to_points(&field)?;
        assert_eq!(&single[..3], &[15., 12., 10.]);
        let batch = weights.average_fields_to_points(&[&field, &other])?;
        assert_eq!(batch[0], single);
        assert_eq!(&batch[1][..3], &[-7.5, -6., -5.]);

        // 放大三个附面，使首面的因子为次正规数 2⁻¹⁰²⁴。
        // 总面积舍入为 s、1.5s、1.75s，首面场值 s 的贡献仍可表示。
        let s = binary_scale(1021);
        let mut large = points;
        large[4][1] = -s;
        large[6][2] = s;
        large[7][2] = 1.75 * s;
        let weights = SurfaceWeights::new(&large, &faces)?;
        let field = [s, 0., 0., 0.];
        let expected = [1., 2. / 3., 4. / 7.];
        assert_eq!(&weights.average_to_points(&field)?[..3], &expected);
        let batch = weights.average_fields_to_points(&[&other, &field])?;
        assert_eq!(&batch[1][..3], &expected);
        Ok(())
    }

    #[test]
    fn single_and_paired_projections_match_across_scale_limits() -> Result<(), MeshError> {
        // XY 平面的直角三角形，底长 2 mm，面积数值等于高。两大项相消后
        // 仍应保留小项。最后一个节点孤立，用于核对 NaN 的位模式。
        let low = binary_scale(-200);
        let high = binary_scale(201).next_down();
        let faces = [[0, 1, 2], [0, 1, 3], [0, 1, 2]];
        for height in [low.next_down(), low, high, high.next_up()] {
            let points = [
                [0.; 3],
                [2., 0., 0.],
                [0., height, 0.],
                [0., -low, 0.],
                [5.; 3],
            ];
            let weights = SurfaceWeights::new(&points, &faces)?;
            for value in [low.next_down(), low, -0., high, high.next_up()] {
                let field = [binary_scale(200), value, -binary_scale(200)];
                let single = weights.average_to_points(&field)?;
                let batch = weights.average_fields_to_points(&[&field, &[0.; 3]])?;
                assert!(
                    single
                        .iter()
                        .zip(&batch[0])
                        .all(|(a, b)| a.to_bits() == b.to_bits())
                );
                assert_eq!(single[3], value);
                assert!(single[4].is_nan());
                if value > 0. {
                    assert!(single[0] > 0.);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn wide_field_exponents_preserve_cancellation_and_rounding() -> Result<(), MeshError> {
        // 同一三角形重复入射。两个大项相消，最小乘积及其余项决定均值。
        let faces = [[0, 1, 2]; 3];
        for (a, v) in [(200, 432), (64, 704)] {
            let large_area = binary_scale(a);
            let large = binary_scale(v + 1).next_down();
            let small = binary_scale(-v).next_up();
            let weights = SurfaceWeights::from_areas(
                3,
                &faces,
                vec![large_area, binary_scale(-a).next_up(), large_area],
            )?;
            for x in [small, binary_scale(-v).next_down(), large, large.next_up()] {
                let field = [large, x, -large];
                let single = weights.average_to_points(&field)?;
                let pair = weights.average_fields_to_points(&[&field, &field])?;
                assert_eq!(single, pair[0]);
                assert!(single[0] > 0.);
            }
        }
        Ok(())
    }

    #[test]
    fn repeated_large_faces_overflow_point_shares() -> Result<(), MeshError> {
        let points = [[0.; 3], [f64::MAX, 0., 0.], [0., 2., 0.]];
        let faces = [[0, 1, 2]; 4];
        let weights = SurfaceWeights::new(&points, &faces)?;
        assert_eq!(weights.point_areas(), Err(MeshError::NumericRange));
        Ok(())
    }

    #[test]
    fn projection_keeps_original_node_indices_across_gaps() -> Result<(), MeshError> {
        let mut points = [[0.; 3]; 64];
        for (i, p) in [3, 8, 41, 63].into_iter().zip(POINTS) {
            points[i] = p;
        }
        let faces = [[3, 8, 41], [8, 3, 63]];
        let projected = SurfaceWeights::new(&points, &faces)?.average_to_points(&[2., 10.])?;
        for (i, &value) in projected.iter().enumerate() {
            match i {
                3 | 8 => assert_eq!(value, 8.),
                41 => assert_eq!(value, 2.),
                63 => assert_eq!(value, 10.),
                _ => assert!(value.is_nan()),
            }
        }
        Ok(())
    }

    #[test]
    fn missing_samples_exclude_their_whole_face() -> Result<(), MeshError> {
        let weights = SurfaceWeights::new(&POINTS, &FACES)?;
        let missing = weights.average_to_points(&[f64::NAN, f64::NEG_INFINITY])?;
        assert_eq!(missing.len(), POINTS.len());
        assert!(missing.iter().all(|x| x.is_nan()));
        let trailing = weights.average_to_points(&[f64::NAN, 7.])?;
        assert_eq!([trailing[0], trailing[1], trailing[3]], [7.; 3]);
        assert!(trailing[2].is_nan() && trailing[4].is_nan());
        let projected = weights.average_to_points(&[-2., f64::INFINITY])?;
        assert_eq!(&projected[..3], &[-2.; 3]);
        assert!(projected[3..].iter().all(|x| x.is_nan()));
        assert_eq!(weights.mean(&[1., 1., 4., f64::NAN, 0.])?, Some(2.));
        assert_eq!(weights.mean(&[f64::NEG_INFINITY, 1., 4., 6., 0.])?, None);
        let empty = SurfaceWeights::new(&POINTS, &[])?;
        assert_eq!(empty.mean(&[0.; 5])?, None);
        assert_eq!(empty.point_areas()?, [0.; 5]);
        assert!(empty.average_to_points(&[])?.iter().all(|x| x.is_nan()));
        Ok(())
    }

    #[test]
    fn mean_ignores_isolated_values_and_excludes_missing_faces() -> Result<(), MeshError> {
        // 同一对三角面，分别触发整列检查和逐面检查。
        for count in [5, 32] {
            let mut points = POINTS.to_vec();
            points.resize(count, [5.; 3]);
            let weights = SurfaceWeights::new(&points, &FACES)?;
            let mut values = vec![0.; count];
            values[2] = 6.;
            values[3] = 30.;
            assert_eq!(weights.mean(&values)?, Some(8.));
            values[count - 1] = f64::NAN;
            assert_eq!(weights.mean(&values)?, Some(8.));
            values[2] = f64::INFINITY;
            assert_eq!(weights.mean(&values)?, Some(10.));
        }
        Ok(())
    }

    #[test]
    fn batched_fields_preserve_masks_order_and_rounding() -> Result<(), MeshError> {
        let weights = SurfaceWeights::new(&POINTS, &FACES)?;
        let fields: [&[f64]; 5] = [
            &[f64::MAX, -f64::MAX],
            &[2., 10.],
            &[f64::NAN, 3.],
            &[-1., f64::INFINITY],
            &[0., -0.],
        ];
        assert!(weights.average_fields_to_points(&[])?.is_empty());
        let batch = weights.average_fields_to_points(&fields)?;
        assert_eq!(batch.len(), fields.len());
        for (column, field) in batch.iter().zip(fields) {
            let expected = weights.average_to_points(field)?;
            assert_eq!(column.len(), expected.len());
            assert!(
                column
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
        }
        assert_eq!(
            weights.average_fields_to_points(&[fields[0], &[]]),
            Err(MeshError::FieldLength {
                expected: 2,
                actual: 0
            })
        );
        Ok(())
    }

    #[test]
    fn invalid_geometry_and_field_lengths_are_located() -> Result<(), MeshError> {
        for face in [[0, 0, 1], [0, 1, 2]] {
            let mut points = POINTS;
            points[2] = [3., 0., 0.];
            assert_eq!(
                SurfaceWeights::new(&points, &[FACES[1], face]).err(),
                Some(MeshError::InvalidTriangle { triangle: 1 })
            );
        }
        assert_eq!(
            SurfaceWeights::new(&POINTS, &[[0, 1, 99]]).err(),
            Some(MeshError::MissingTriangleNode {
                triangle: 0,
                node: 99
            })
        );
        let mut points = POINTS;
        points[4][2] = f64::INFINITY;
        assert_eq!(
            SurfaceWeights::new(&points, &[[0, 1, 4]]).err(),
            Some(MeshError::NonFinitePoint { node: 4 })
        );
        let weights = SurfaceWeights::new(&points, &FACES)?;
        assert_eq!(
            weights.mean(&[1.; 6]),
            Err(MeshError::FieldLength {
                expected: 5,
                actual: 6
            })
        );
        assert_eq!(
            weights.average_to_points(&[1.]),
            Err(MeshError::FieldLength {
                expected: 2,
                actual: 1
            })
        );
        Ok(())
    }

    #[test]
    fn weighted_values_need_not_fit_an_unscaled_sum() -> Result<(), MeshError> {
        let weights = SurfaceWeights::new(&POINTS, &FACES)?;
        let large = f64::MAX;
        let projected = weights.average_to_points(&[large, large])?;
        assert_eq!(&projected[..4], &[large; 4]);
        assert_eq!(weights.mean(&[large; 5])?, Some(large));
        assert_eq!(weights.mean(&[1e18, 3., -1e18, -1e18, 0.])?, Some(1.));
        Ok(())
    }

    #[test]
    fn extreme_area_scales_preserve_constant_fields() -> Result<(), MeshError> {
        // XY 平面的直角三角形，底长 2，面积等于高。覆盖次正规面积及次正规倒数。
        let faces = [[0, 1, 2]];
        for height in [f64::from_bits(1), f64::MIN_POSITIVE, f64::MAX] {
            let points = [[0.; 3], [2., 0., 0.], [0., height, 0.]];
            let weights = SurfaceWeights::new(&points, &faces)?;
            assert_eq!(weights.areas(), [height]);
            assert_eq!(weights.average_to_points(&[-2.])?, [-2.; 3]);
            assert_eq!(weights.mean(&[-2.; 3])?, Some(-2.));
        }
        Ok(())
    }

    #[test]
    fn doubled_area_can_exceed_the_finite_range() -> Result<(), MeshError> {
        let points = [[0.; 3], [f64::MAX, 0., 0.], [0., 2., 0.]];
        let faces = [[0, 1, 2], [0, 2, 1]];
        let weights = SurfaceWeights::new(&points, &faces)?;
        assert_eq!(weights.areas(), [f64::MAX; 2]);
        // 前一列溢出优先于后一列长度错误，含缺测列则仅累计参与的面积。
        for second in [&[1., 1.][..], &[]] {
            assert_eq!(
                weights.average_fields_to_points(&[&[0., 1.], second]),
                Err(MeshError::NumericRange)
            );
        }
        assert_eq!(
            weights.average_fields_to_points(&[&[1., f64::NAN], &[f64::NAN, 2.]])?,
            [vec![1.; 3], vec![2.; 3]]
        );
        assert_eq!(weights.mean(&[1.; 3]), Err(MeshError::NumericRange));
        assert_eq!(
            weights.average_to_points(&[0., 1.]),
            Err(MeshError::NumericRange)
        );
        Ok(())
    }

    #[test]
    fn tiny_relative_area_can_still_contribute() -> Result<(), MeshError> {
        let points = [[0.; 3], [2., 0., 0.], [0., 1e-200, 0.], [0., 0., 1e200]];
        let weights = SurfaceWeights::new(&points, &FACES)?;
        let values = weights.average_to_points(&[1e300, 0.])?;
        assert!((values[0] / 1e-100 - 1.).abs() < 4. * f64::EPSILON);
        let points = [[0.; 3], [2., 0., 0.], [0., 2., 0.], [0., 0., 1e308]];
        let weights = SurfaceWeights::new(&points, &FACES)?;
        let values = weights.average_to_points(&[1e308, 0.])?;
        assert!((values[0] - 2.).abs() < 4. * f64::EPSILON);
        Ok(())
    }

    #[test]
    fn very_thin_faces_retain_their_area() -> Result<(), MeshError> {
        let faces = [[0, 1, 2]];
        let points = [[0.; 3], [2., 0., 0.], [1., 1e-200, 0.]];
        assert_eq!(SurfaceWeights::new(&points, &faces)?.areas(), [1e-200]);
        for scale in [1e-200, 1e200] {
            let points = [[0.; 3], [scale, 0., 0.], [0., scale, 0.]];
            assert_eq!(
                SurfaceWeights::new(&points, &faces).err(),
                Some(MeshError::NumericRange)
            );
        }
        Ok(())
    }

    #[test]
    fn distant_vertex_does_not_erase_the_opposite_edge() -> Result<(), MeshError> {
        let points = [[1e16, 1e16, 0.], [0.; 3], [1., 0., 0.]];
        let faces = [[0, 1, 2], [2, 1, 0], [1, 2, 0]];
        assert_eq!(SurfaceWeights::new(&points, &faces)?.areas(), [5e15; 3]);
        Ok(())
    }

    #[test]
    fn nearly_opposite_fields_keep_a_small_mean() -> Result<(), MeshError> {
        let faces = [[0, 1, 2]; 2];
        let weights = SurfaceWeights::new(&POINTS, &faces)?;
        for values in [[1e16, -1e16 + 2.], [-1e16 + 2., 1e16]] {
            assert_eq!(&weights.average_to_points(&values)?[..3], &[1.; 3]);
        }
        Ok(())
    }

    #[test]
    fn node_values_cancel_across_faces_before_rounding() -> Result<(), MeshError> {
        let points = [[0.; 3], [2., 0., 0.], [0., 1., 0.], [0., -1., 0.]];
        let weights = SurfaceWeights::new(&points, &FACES)?;
        assert_eq!(weights.mean(&[3., 0., 1e18, -1e18])?, Some(1.));
        Ok(())
    }

    #[test]
    fn equal_areas_preserve_a_small_intermediate_term() -> Result<(), MeshError> {
        let mut points = POINTS;
        points[3] = [0., 0., 1.];
        points[4] = [0., -1., 0.];
        let faces = [[0, 1, 2], [0, 1, 3], [0, 1, 4]];
        let weights = SurfaceWeights::new(&points, &faces)?;
        assert_eq!(weights.average_to_points(&[1e18, 3., -1e18])?[0], 1.);
        assert_eq!(weights.mean(&[0., 0., 3e18, 9., -3e18])?, Some(1.));
        Ok(())
    }
}
