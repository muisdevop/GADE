//! §11.3 scoring: weighted category mean and a bootstrap 95% interval.

#[derive(Clone, Debug)]
pub struct TaskScore {
    pub id: String,
    pub category: String,
    pub tests_passed_ratio: f64,
    pub diff_minimality: f64,
    pub human_review: f64,
    pub unattended: bool,
}

impl TaskScore {
    pub fn score(&self) -> f64 {
        (0.7 * self.tests_passed_ratio + 0.2 * self.diff_minimality + 0.1 * self.human_review)
            .clamp(0.0, 1.0)
    }
}

pub fn category_means(tasks: &[TaskScore], weights: &[(String, f64)]) -> Vec<(String, f64, f64)> {
    weights
        .iter()
        .map(|(cat, weight)| {
            let scores: Vec<f64> = tasks
                .iter()
                .filter(|t| t.category == *cat)
                .map(TaskScore::score)
                .collect();
            let mean = if scores.is_empty() {
                0.0
            } else {
                scores.iter().sum::<f64>() / scores.len() as f64
            };
            (cat.clone(), *weight, mean)
        })
        .collect()
}

pub fn weighted_score(means: &[(String, f64, f64)]) -> f64 {
    means.iter().map(|(_, weight, mean)| weight * mean).sum()
}

pub fn unattended_rate(tasks: &[TaskScore]) -> f64 {
    if tasks.is_empty() {
        return 0.0;
    }
    let done = tasks.iter().filter(|t| t.unattended).count();
    done as f64 / tasks.len() as f64
}

/// Bootstrap 95% interval. Resamples inside each category so every weight stays defined.
pub fn bootstrap_ci95(
    tasks: &[TaskScore],
    weights: &[(String, f64)],
    samples: usize,
) -> (f64, f64) {
    let mut rng = Lcg(0x5A17_u64);
    let mut draws = Vec::with_capacity(samples);
    for _ in 0..samples {
        let mut resampled = Vec::with_capacity(tasks.len());
        for (cat, _) in weights {
            let pool: Vec<&TaskScore> = tasks.iter().filter(|t| t.category == *cat).collect();
            if pool.is_empty() {
                continue;
            }
            for _ in 0..pool.len() {
                let pick = pool[rng.usize(pool.len())];
                resampled.push(TaskScore {
                    id: pick.id.clone(),
                    category: pick.category.clone(),
                    tests_passed_ratio: pick.tests_passed_ratio,
                    diff_minimality: pick.diff_minimality,
                    human_review: pick.human_review,
                    unattended: pick.unattended,
                });
            }
        }
        let means = category_means(&resampled, weights);
        draws.push(weighted_score(&means));
    }
    draws.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if draws.is_empty() {
        return (0.0, 0.0);
    }
    let lo = percentile(&draws, 0.025);
    let hi = percentile(&draws, 0.975);
    (lo, hi)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p * (sorted.len() as f64 - 1.0)).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.0
    }

    fn usize(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() as usize) % n
        }
    }
}

pub fn diff_minimality(expected: &[String], actual: &[String]) -> f64 {
    use std::collections::HashSet;
    let expected: HashSet<&str> = expected.iter().map(String::as_str).collect();
    let actual: HashSet<&str> = actual.iter().map(String::as_str).collect();
    if expected.is_empty() && actual.is_empty() {
        return 1.0;
    }
    let inter = expected.intersection(&actual).count() as f64;
    let union = expected.union(&actual).count() as f64;
    if union == 0.0 {
        1.0
    } else {
        inter / union
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(cat: &str, tests: f64) -> TaskScore {
        TaskScore {
            id: format!("{cat}-{tests}"),
            category: cat.into(),
            tests_passed_ratio: tests,
            diff_minimality: 1.0,
            human_review: tests,
            unattended: true,
        }
    }

    #[test]
    fn formula_and_weights() {
        let t = task("bugfix", 1.0);
        assert!((t.score() - 1.0).abs() < 1e-9);
        let weights = vec![("bugfix".into(), 0.6), ("git".into(), 0.4)];
        let mut zero = task("git", 0.0);
        zero.diff_minimality = 0.0;
        zero.human_review = 0.0;
        let tasks = vec![task("bugfix", 1.0), zero];
        let means = category_means(&tasks, &weights);
        let score = weighted_score(&means);
        assert!((score - 0.6).abs() < 1e-9);
        assert!((unattended_rate(&tasks) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn bootstrap_interval_contains_the_point_estimate() {
        let weights = vec![("bugfix".into(), 1.0)];
        let tasks = vec![task("bugfix", 0.5), task("bugfix", 1.0)];
        let means = category_means(&tasks, &weights);
        let point = weighted_score(&means);
        let (lo, hi) = bootstrap_ci95(&tasks, &weights, 200);
        assert!(
            lo <= point + 1e-9 && point <= hi + 1e-9,
            "{lo} {point} {hi}"
        );
    }

    #[test]
    fn minimality_penalizes_extra_files() {
        let expected = vec!["a.py".into()];
        let actual = vec!["a.py".into(), "b.py".into()];
        assert!((diff_minimality(&expected, &actual) - 0.5).abs() < 1e-9);
        assert!((diff_minimality(&[], &[]) - 1.0).abs() < 1e-9);
    }
}
