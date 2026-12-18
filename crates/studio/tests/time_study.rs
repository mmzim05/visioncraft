//! The time study of scan times: the numbers a cycle budget is judged by.

use studio::study;

type Test = Result<(), &'static str>;

#[test]
fn a_hundred_scan_times_give_the_nearest_rank_percentiles_and_the_budget_count() -> Test {
    // 1, 2, ... 100 ms.
    let times: Vec<f64> = (1..=100).map(f64::from).collect();
    let result = study(&times, 90.0).ok_or("no study")?;
    assert_eq!(result.scans, 100);
    assert_eq!((result.min, result.max), (1.0, 100.0));
    assert_eq!(result.mean, 50.5);
    assert_eq!(result.p95, 95.0);
    assert_eq!(result.p99, 99.0);
    // The standard deviation of 1..=100 is sqrt((100^2 - 1) / 12).
    assert!(
        (result.jitter - 28.866_070_047_722_12).abs() < 1e-9,
        "{}",
        result.jitter
    );
    assert_eq!(result.over_budget, Some(10), "91 to 100 are over 90");
    Ok(())
}

#[test]
fn a_steady_scan_has_no_jitter_and_no_budget_means_no_count() -> Test {
    let result = study(&[12.0; 5], 0.0).ok_or("no study")?;
    assert_eq!((result.p95, result.p99, result.jitter), (12.0, 12.0, 0.0));
    assert_eq!(result.over_budget, None);
    assert!(study(&[], 10.0).is_none());
    Ok(())
}

#[test]
fn one_scan_is_its_own_percentile() -> Test {
    let result = study(&[7.5], 5.0).ok_or("no study")?;
    assert_eq!((result.p95, result.min, result.max), (7.5, 7.5, 7.5));
    assert_eq!(result.over_budget, Some(1));
    Ok(())
}
