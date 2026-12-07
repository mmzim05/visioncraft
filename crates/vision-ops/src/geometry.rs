use tool_api::{Circle, Ellipse, Line, Point, Transform};

/// Solves `matrix * x = rhs` for a 3x3 system by Gaussian elimination with pivoting.
/// Returns `None` when the matrix is singular.
fn solve3(mut matrix: [[f64; 3]; 3], mut rhs: [f64; 3]) -> Option<[f64; 3]> {
    for column in 0..3 {
        let pivot = (column..3).max_by(|a, b| {
            matrix[*a][column]
                .abs()
                .total_cmp(&matrix[*b][column].abs())
        })?;
        if matrix[pivot][column].abs() < 1e-12 {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let pivot_row = matrix[column];
        for row in column + 1..3 {
            let factor = matrix[row][column] / pivot_row[column];
            for (cell, pivot_cell) in matrix[row].iter_mut().zip(pivot_row).skip(column) {
                *cell -= factor * pivot_cell;
            }
            rhs[row] -= factor * rhs[column];
        }
    }
    let mut solution = [0.0; 3];
    for row in (0..3).rev() {
        let known: f64 = (row + 1..3).map(|k| matrix[row][k] * solution[k]).sum();
        solution[row] = (rhs[row] - known) / matrix[row][row];
    }
    Some(solution)
}

/// Fits a line through points by total least squares, which treats both axes alike so
/// vertical lines work. The returned segment runs between the projections of the two
/// outermost points. The second value is the root mean square distance of the points.
pub fn fit_line(points: &[Point]) -> Option<(Line, f64)> {
    if points.len() < 2 {
        return None;
    }
    let count = points.len() as f64;
    let (mean_x, mean_y) = (
        points.iter().map(|p| p.x).sum::<f64>() / count,
        points.iter().map(|p| p.y).sum::<f64>() / count,
    );
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for point in points {
        let (dx, dy) = (point.x - mean_x, point.y - mean_y);
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
    }
    let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (dir_x, dir_y) = (angle.cos(), angle.sin());
    let along = |p: &Point| (p.x - mean_x) * dir_x + (p.y - mean_y) * dir_y;
    let across = |p: &Point| -(p.x - mean_x) * dir_y + (p.y - mean_y) * dir_x;
    let low = points.iter().map(along).fold(f64::INFINITY, f64::min);
    let high = points.iter().map(along).fold(f64::NEG_INFINITY, f64::max);
    if (high - low) < 1e-12 {
        return None;
    }
    let rms = (points.iter().map(|p| across(p).powi(2)).sum::<f64>() / count).sqrt();
    let at = |t: f64| Point::new(mean_x + t * dir_x, mean_y + t * dir_y);
    Some((
        Line {
            a: at(low),
            b: at(high),
        },
        rms,
    ))
}

/// Fits a circle through points with the algebraic least squares method (Kasa). The second
/// value is the root mean square difference between each point's distance from the center
/// and the radius. Needs three points that are not on one line.
pub fn fit_circle(points: &[Point]) -> Option<(Circle, f64)> {
    if points.len() < 3 {
        return None;
    }
    let count = points.len() as f64;
    let (mean_x, mean_y) = (
        points.iter().map(|p| p.x).sum::<f64>() / count,
        points.iter().map(|p| p.y).sum::<f64>() / count,
    );
    // Work around the mean for numeric stability: solve x^2 + y^2 + D x + E y + F = 0.
    let mut matrix = [[0.0; 3]; 3];
    let mut rhs = [0.0; 3];
    for point in points {
        let (x, y) = (point.x - mean_x, point.y - mean_y);
        let row = [x, y, 1.0];
        let target = -(x * x + y * y);
        for i in 0..3 {
            for j in 0..3 {
                matrix[i][j] += row[i] * row[j];
            }
            rhs[i] += row[i] * target;
        }
    }
    let [d, e, f] = solve3(matrix, rhs)?;
    let (center_x, center_y) = (-d / 2.0, -e / 2.0);
    let radius_squared = center_x * center_x + center_y * center_y - f;
    if radius_squared <= 0.0 {
        return None;
    }
    let radius = radius_squared.sqrt();
    let center = Point::new(center_x + mean_x, center_y + mean_y);
    let error = (points
        .iter()
        .map(|p| (p.distance_to(center) - radius).powi(2))
        .sum::<f64>()
        / count)
        .sqrt();
    Some((Circle { center, radius }, error))
}

/// Finds the affine transform that maps `from` points to `to` points with the least squared
/// error. Needs at least three pairs that are not on one line. The second value is the root
/// mean square distance between the mapped points and their targets.
pub fn fit_affine(from: &[Point], to: &[Point]) -> Option<(Transform, f64)> {
    if from.len() != to.len() || from.len() < 3 {
        return None;
    }
    let mut matrix = [[0.0; 3]; 3];
    let (mut rhs_x, mut rhs_y) = ([0.0; 3], [0.0; 3]);
    for (source, target) in from.iter().zip(to) {
        let row = [source.x, source.y, 1.0];
        for i in 0..3 {
            for j in 0..3 {
                matrix[i][j] += row[i] * row[j];
            }
            rhs_x[i] += row[i] * target.x;
            rhs_y[i] += row[i] * target.y;
        }
    }
    let [a, b, tx] = solve3(matrix, rhs_x)?;
    let [c, d, ty] = solve3(matrix, rhs_y)?;
    let transform = Transform { a, b, c, d, tx, ty };
    let error = (from
        .iter()
        .zip(to)
        .map(|(source, target)| transform.apply(*source).distance_to(*target).powi(2))
        .sum::<f64>()
        / from.len() as f64)
        .sqrt();
    Some((transform, error))
}

type Matrix3 = [[f64; 3]; 3];

fn multiply(a: &Matrix3, b: &Matrix3) -> Matrix3 {
    let mut out = [[0.0; 3]; 3];
    for (row, out_row) in out.iter_mut().enumerate() {
        for (column, cell) in out_row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[row][k] * b[k][column]).sum();
        }
    }
    out
}

fn inverse3(m: &Matrix3) -> Option<Matrix3> {
    let cofactor = |r: usize, c: usize| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let determinant: f64 = (0..3).map(|c| m[0][c] * cofactor(0, c)).sum();
    if determinant.abs() < 1e-14 {
        return None;
    }
    let mut out = [[0.0; 3]; 3];
    for (r, out_row) in out.iter_mut().enumerate() {
        for (c, cell) in out_row.iter_mut().enumerate() {
            *cell = cofactor(c, r) / determinant;
        }
    }
    Some(out)
}

/// The real roots of a 3x3 matrix's characteristic polynomial.
fn real_eigenvalues(m: &Matrix3) -> Vec<f64> {
    let trace = m[0][0] + m[1][1] + m[2][2];
    let minors = m[0][0] * m[1][1] - m[0][1] * m[1][0] + m[0][0] * m[2][2] - m[0][2] * m[2][0]
        + m[1][1] * m[2][2]
        - m[1][2] * m[2][1];
    let determinant = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    // l^3 - trace l^2 + minors l - determinant = 0, as t^3 + p t + q = 0 with l = t + trace / 3.
    let shift = trace / 3.0;
    let p = minors - trace * trace / 3.0;
    let q = -2.0 * trace.powi(3) / 27.0 + trace * minors / 3.0 - determinant;
    let discriminant = (q / 2.0).powi(2) + (p / 3.0).powi(3);
    if discriminant > 0.0 {
        let root = discriminant.sqrt();
        vec![(-q / 2.0 + root).cbrt() + (-q / 2.0 - root).cbrt() + shift]
    } else {
        let radius = (-p / 3.0).max(0.0).sqrt();
        if radius < 1e-300 {
            return vec![shift];
        }
        let angle = (-q / (2.0 * radius.powi(3))).clamp(-1.0, 1.0).acos();
        (0..3)
            .map(|k| {
                2.0 * radius * ((angle + std::f64::consts::TAU * f64::from(k)) / 3.0).cos() + shift
            })
            .collect()
    }
}

/// A vector `v` with `(m - lambda I) v = 0`, from the cross product of two of its rows.
fn eigenvector(m: &Matrix3, lambda: f64) -> Option<[f64; 3]> {
    let rows = [
        [m[0][0] - lambda, m[0][1], m[0][2]],
        [m[1][0], m[1][1] - lambda, m[1][2]],
        [m[2][0], m[2][1], m[2][2] - lambda],
    ];
    let cross = |a: &[f64; 3], b: &[f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let candidates = [
        cross(&rows[0], &rows[1]),
        cross(&rows[0], &rows[2]),
        cross(&rows[1], &rows[2]),
    ];
    candidates
        .into_iter()
        .max_by(|a, b| {
            a.iter()
                .map(|v| v * v)
                .sum::<f64>()
                .total_cmp(&b.iter().map(|v| v * v).sum::<f64>())
        })
        .filter(|v| v.iter().map(|x| x * x).sum::<f64>() > 1e-24)
}

/// Fits an ellipse by direct least squares (Fitzgibbon, in the numerically stable form of
/// Halir and Flusser). Needs five points. The second value is the root mean square of the
/// first-order (Sampson) distance of the points from the ellipse.
pub fn fit_ellipse(points: &[Point]) -> Option<(Ellipse, f64)> {
    if points.len() < 5 {
        return None;
    }
    let count = points.len() as f64;
    let (mean_x, mean_y) = (
        points.iter().map(|p| p.x).sum::<f64>() / count,
        points.iter().map(|p| p.y).sum::<f64>() / count,
    );
    let scale = (points
        .iter()
        .map(|p| (p.x - mean_x).powi(2) + (p.y - mean_y).powi(2))
        .sum::<f64>()
        / count)
        .sqrt();
    if scale < 1e-12 {
        return None;
    }
    let normalized: Vec<(f64, f64)> = points
        .iter()
        .map(|p| ((p.x - mean_x) / scale, (p.y - mean_y) / scale))
        .collect();
    let (mut s1, mut s2, mut s3) = ([[0.0; 3]; 3], [[0.0; 3]; 3], [[0.0; 3]; 3]);
    for (x, y) in &normalized {
        let quadratic = [x * x, x * y, y * y];
        let linear = [*x, *y, 1.0];
        for i in 0..3 {
            for j in 0..3 {
                s1[i][j] += quadratic[i] * quadratic[j];
                s2[i][j] += quadratic[i] * linear[j];
                s3[i][j] += linear[i] * linear[j];
            }
        }
    }
    let t = {
        let s3_inverse = inverse3(&s3)?;
        let s2_transposed = [
            [s2[0][0], s2[1][0], s2[2][0]],
            [s2[0][1], s2[1][1], s2[2][1]],
            [s2[0][2], s2[1][2], s2[2][2]],
        ];
        let product = multiply(&s3_inverse, &s2_transposed);
        product.map(|row| row.map(|value| -value))
    };
    let s2_t = multiply(&s2, &t);
    let mut reduced = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            reduced[i][j] = s1[i][j] + s2_t[i][j];
        }
    }
    // Multiply by the inverse of the constraint matrix [[0, 0, 2], [0, -1, 0], [2, 0, 0]].
    let constrained = [
        [
            reduced[2][0] / 2.0,
            reduced[2][1] / 2.0,
            reduced[2][2] / 2.0,
        ],
        [-reduced[1][0], -reduced[1][1], -reduced[1][2]],
        [
            reduced[0][0] / 2.0,
            reduced[0][1] / 2.0,
            reduced[0][2] / 2.0,
        ],
    ];
    let quadratic = real_eigenvalues(&constrained)
        .into_iter()
        .filter_map(|lambda| eigenvector(&constrained, lambda))
        .find(|v| 4.0 * v[0] * v[2] - v[1] * v[1] > 0.0)?;
    let linear: [f64; 3] = std::array::from_fn(|i| (0..3).map(|j| t[i][j] * quadratic[j]).sum());
    let [a, b, c] = quadratic;
    let [d, e, f] = linear;
    // Conic a x^2 + b x y + c y^2 + d x + e y + f = 0 in normalized coordinates.
    let determinant = 4.0 * a * c - b * b;
    let (x0, y0) = (
        (b * e - 2.0 * c * d) / determinant,
        (b * d - 2.0 * a * e) / determinant,
    );
    let value_at_center = a * x0 * x0 + b * x0 * y0 + c * y0 * y0 + d * x0 + e * y0 + f;
    let (trace, difference) = (a + c, ((a - c).powi(2) + b * b).sqrt());
    let (lambda_1, lambda_2) = ((trace + difference) / 2.0, (trace - difference) / 2.0);
    let (radius_1, radius_2) = (
        (-value_at_center / lambda_1).sqrt(),
        (-value_at_center / lambda_2).sqrt(),
    );
    if !(radius_1.is_finite() && radius_2.is_finite()) || radius_1 <= 0.0 || radius_2 <= 0.0 {
        return None;
    }
    // radius_1 goes with the larger eigenvalue, so it is the shorter semi-axis.
    let (major, minor) = (radius_1.max(radius_2), radius_1.min(radius_2));
    let minor_angle = 0.5 * b.atan2(a - c);
    let major_angle = if radius_1 >= radius_2 {
        minor_angle
    } else {
        minor_angle + std::f64::consts::FRAC_PI_2
    };
    let ellipse = Ellipse {
        center: Point::new(mean_x + scale * x0, mean_y + scale * y0),
        radius_x: major * scale,
        radius_y: minor * scale,
        angle_deg: major_angle.to_degrees().rem_euclid(180.0),
    };
    let sampson = normalized
        .iter()
        .map(|(x, y)| {
            let value = a * x * x + b * x * y + c * y * y + d * x + e * y + f;
            let (gx, gy) = (2.0 * a * x + b * y + d, b * x + 2.0 * c * y + e);
            (value / gx.hypot(gy).max(1e-300) * scale).powi(2)
        })
        .sum::<f64>();
    Some((ellipse, (sampson / count).sqrt()))
}

fn distance_to_line(line: &Line, point: Point) -> f64 {
    let (dx, dy) = (line.b.x - line.a.x, line.b.y - line.a.y);
    let length = dx.hypot(dy).max(f64::EPSILON);
    ((point.x - line.a.x) * dy - (point.y - line.a.y) * dx).abs() / length
}

/// The index sets to try: every combination when there are few enough, otherwise a fixed
/// pseudo-random selection, so the result does not change from run to run.
fn samples(count: usize, size: usize, limit: usize) -> Vec<Vec<usize>> {
    fn all(
        count: usize,
        size: usize,
        start: usize,
        current: &mut Vec<usize>,
        out: &mut Vec<Vec<usize>>,
    ) {
        if current.len() == size {
            out.push(current.clone());
            return;
        }
        for index in start..count {
            current.push(index);
            all(count, size, index + 1, current, out);
            current.pop();
        }
    }
    let combinations = (0..size).fold(1.0_f64, |total, i| {
        total * (count - i) as f64 / (i + 1) as f64
    });
    let mut out = Vec::new();
    if combinations <= limit as f64 {
        all(count, size, 0, &mut Vec::new(), &mut out);
        return out;
    }
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    while out.len() < limit {
        let mut picked = Vec::with_capacity(size);
        while picked.len() < size {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let index = (state >> 33) as usize % count;
            if !picked.contains(&index) {
                picked.push(index);
            }
        }
        out.push(picked);
    }
    out
}

/// Fits a shape that ignores outliers (RANSAC): tries shapes through small samples of the
/// points, keeps the one that most points lie within `tolerance` of, and refits to those
/// points. Returns the shape, its error and the points it kept.
fn robust<S>(
    points: &[Point],
    size: usize,
    tolerance: f64,
    fit: impl Fn(&[Point]) -> Option<(S, f64)>,
    distance: impl Fn(&S, Point) -> f64,
) -> Option<(S, f64, Vec<Point>)> {
    if points.len() < size {
        return None;
    }
    let mut best: Option<(usize, f64, Vec<Point>)> = None;
    for sample in samples(points.len(), size, 20_000) {
        let chosen: Vec<Point> = sample.iter().map(|index| points[*index]).collect();
        let Some((shape, _)) = fit(&chosen) else {
            continue;
        };
        let inliers: Vec<Point> = points
            .iter()
            .copied()
            .filter(|p| distance(&shape, *p) <= tolerance)
            .collect();
        let spread: f64 = inliers.iter().map(|p| distance(&shape, *p).powi(2)).sum();
        let better = best.as_ref().is_none_or(|(count, best_spread, _)| {
            inliers.len() > *count || (inliers.len() == *count && spread < *best_spread)
        });
        if better {
            best = Some((inliers.len(), spread, inliers));
        }
    }
    let (_, _, mut kept) = best?;
    let mut result = fit(&kept)?;
    for _ in 0..2 {
        let inside: Vec<Point> = points
            .iter()
            .copied()
            .filter(|p| distance(&result.0, *p) <= tolerance)
            .collect();
        if inside.len() < size || inside.len() == kept.len() {
            break;
        }
        kept = inside;
        result = fit(&kept)?;
    }
    Some((result.0, result.1, kept))
}

/// Like [`fit_line`], but ignores points further than `tolerance` pixels from the line.
pub fn robust_line(points: &[Point], tolerance: f64) -> Option<(Line, f64, Vec<Point>)> {
    robust(points, 2, tolerance, fit_line, distance_to_line)
}

/// Like [`fit_circle`], but ignores points further than `tolerance` pixels from the circle.
pub fn robust_circle(points: &[Point], tolerance: f64) -> Option<(Circle, f64, Vec<Point>)> {
    robust(points, 3, tolerance, fit_circle, |circle, point| {
        (point.distance_to(circle.center) - circle.radius).abs()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn a_line_through_exact_points_has_no_error() {
        let points: Vec<Point> = (0..5)
            .map(|i| Point::new(f64::from(i), 2.0 * f64::from(i) + 1.0))
            .collect();
        let (line, rms) = fit_line(&points).unwrap_or((
            Line {
                a: Point::new(0.0, 0.0),
                b: Point::new(0.0, 0.0),
            },
            1.0,
        ));
        assert!(rms < 1e-9);
        assert!(close(line.a.x, 0.0) && close(line.a.y, 1.0));
        assert!(close(line.b.x, 4.0) && close(line.b.y, 9.0));
    }

    #[test]
    fn a_vertical_line_works() {
        let points = [
            Point::new(3.0, 0.0),
            Point::new(3.0, 5.0),
            Point::new(3.0, 10.0),
        ];
        let fitted = fit_line(&points);
        assert!(
            fitted.is_some_and(|(line, rms)| rms < 1e-9
                && close(line.a.x, 3.0)
                && close(line.b.x, 3.0))
        );
    }

    #[test]
    fn identical_points_have_no_line() {
        assert!(fit_line(&[Point::new(1.0, 1.0), Point::new(1.0, 1.0)]).is_none());
        assert!(fit_line(&[Point::new(1.0, 1.0)]).is_none());
    }

    #[test]
    fn a_circle_is_recovered_from_points_on_it() {
        let points: Vec<Point> = (0..8)
            .map(|i| {
                let angle = f64::from(i) * std::f64::consts::FRAC_PI_4;
                Point::new(10.0 + 5.0 * angle.cos(), -3.0 + 5.0 * angle.sin())
            })
            .collect();
        let fitted = fit_circle(&points);
        assert!(fitted.is_some_and(|(circle, rms)| {
            rms < 1e-9
                && close(circle.center.x, 10.0)
                && close(circle.center.y, -3.0)
                && close(circle.radius, 5.0)
        }));
    }

    #[test]
    fn points_on_a_line_have_no_circle() {
        let points = [
            Point::new(0.0, 0.0),
            Point::new(1.0, 1.0),
            Point::new(2.0, 2.0),
        ];
        assert!(fit_circle(&points).is_none());
    }

    #[test]
    fn an_affine_transform_is_recovered_from_pairs() {
        let truth = Transform {
            a: 0.5,
            b: -0.1,
            c: 0.1,
            d: 0.5,
            tx: 7.0,
            ty: -2.0,
        };
        let from = [
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            Point::new(0.0, 100.0),
            Point::new(80.0, 60.0),
        ];
        let to: Vec<Point> = from.iter().map(|p| truth.apply(*p)).collect();
        let fitted = fit_affine(&from, &to);
        assert!(fitted.is_some_and(|(found, rms)| {
            rms < 1e-9
                && close(found.a, truth.a)
                && close(found.b, truth.b)
                && close(found.c, truth.c)
                && close(found.d, truth.d)
                && close(found.tx, truth.tx)
                && close(found.ty, truth.ty)
        }));
    }

    #[test]
    fn too_few_or_collinear_pairs_have_no_transform() {
        let line = [
            Point::new(0.0, 0.0),
            Point::new(1.0, 1.0),
            Point::new(2.0, 2.0),
        ];
        assert!(fit_affine(&line, &line).is_none());
        assert!(fit_affine(&line[..2], &line[..2]).is_none());
    }

    #[test]
    fn an_outlier_is_dropped_from_a_line() {
        let mut points: Vec<Point> = (0..10)
            .map(|i| Point::new(f64::from(i), 0.5 * f64::from(i)))
            .collect();
        points.push(Point::new(5.0, 40.0));
        let result = robust_line(&points, 0.5);
        assert!(result.is_some_and(|(_, rms, kept)| kept.len() == 10 && rms < 1e-9));
    }

    #[test]
    fn an_outlier_is_dropped_from_a_circle() {
        let mut points: Vec<Point> = (0..12)
            .map(|i| {
                let angle = f64::from(i) * std::f64::consts::TAU / 12.0;
                Point::new(20.0 + 8.0 * angle.cos(), 20.0 + 8.0 * angle.sin())
            })
            .collect();
        points.push(Point::new(45.0, 45.0));
        let result = robust_circle(&points, 0.5);
        assert!(
            result.is_some_and(|(circle, _, kept)| kept.len() == 12 && close(circle.radius, 8.0))
        );
    }

    #[test]
    fn a_rotated_ellipse_is_recovered() {
        let (center, a, b, angle) = (Point::new(40.0, 25.0), 20.0, 8.0, 30.0_f64.to_radians());
        let points: Vec<Point> = (0..24)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / 24.0;
                let (u, v) = (a * t.cos(), b * t.sin());
                Point::new(
                    center.x + u * angle.cos() - v * angle.sin(),
                    center.y + u * angle.sin() + v * angle.cos(),
                )
            })
            .collect();
        let fitted = fit_ellipse(&points);
        assert!(fitted.is_some_and(|(ellipse, rms)| {
            rms < 1e-9
                && ellipse.center.distance_to(center) < 1e-6
                && close(ellipse.radius_x, a)
                && close(ellipse.radius_y, b)
                && close(ellipse.angle_deg, 30.0)
        }));
    }

    #[test]
    fn a_circle_is_a_round_ellipse_and_bad_points_fail() {
        let points: Vec<Point> = (0..12)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / 12.0;
                Point::new(5.0 + 3.0 * t.cos(), 5.0 + 3.0 * t.sin())
            })
            .collect();
        let fitted = fit_ellipse(&points);
        assert!(fitted.is_some_and(
            |(ellipse, _)| close(ellipse.radius_x, 3.0) && close(ellipse.radius_y, 3.0)
        ));
        assert!(fit_ellipse(&points[..4]).is_none());
        let line: Vec<Point> = (0..8)
            .map(|i| Point::new(f64::from(i), f64::from(i)))
            .collect();
        assert!(fit_ellipse(&line).is_none());
    }
}
