use tool_api::{Circle, Line, Point, Transform};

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
}
