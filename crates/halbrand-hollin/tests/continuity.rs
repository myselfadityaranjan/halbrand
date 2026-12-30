//! Comparing a person with their own earlier sessions.

use std::collections::BTreeSet;

use halbrand_anor::{InputMode, PhysicalUnit};
use halbrand_estel::grouped_interval;
use halbrand_hollin::continuity::{
    choose_threshold, evaluate, Comparison, ContinuityError, Distance, Feature, Missing,
    NoDistance, Population, Profile, Rules, Samples,
};
use proptest::prelude::*;

use InputMode::{Assisted, MouseKeyboard, Touch};
use PhysicalUnit::{Count, Dimensionless, Milliseconds, Ratio};

fn feature(name: &str, unit: PhysicalUnit) -> Feature {
    Feature {
        name: name.to_owned(),
        unit,
    }
}

fn gap_and_path() -> Vec<Feature> {
    vec![feature("gap", Milliseconds), feature("path", Ratio)]
}

fn samples<const N: usize>(features: &[Feature], rows: &[[f64; N]]) -> Samples {
    let rows = rows.iter().map(|row| row.map(Some).to_vec()).collect();
    Samples::new(features.to_vec(), rows).unwrap()
}

/// Names people 0, 1, 2 and so on, with so many samples each.
fn people(count: usize, each: usize) -> Vec<String> {
    (0..count * each).map(|i| (i / each).to_string()).collect()
}

/// The scale that these values of one feature give, each from another person.
fn scale_of(unit: PhysicalUnit, values: &[f64]) -> Result<Option<f64>, ContinuityError> {
    // The second feature varies, so that the first one may be left out.
    let features = [feature("f", unit), feature("other", Milliseconds)];
    let rows: Vec<[f64; 2]> = (0..).zip(values).map(|(i, v)| [*v, f64::from(i)]).collect();
    let samples = samples(&features, &rows);
    let population = Population::learn(&samples, &people(values.len(), 1), Rules::default())?;
    Ok(population.scales()[0])
}

/// A population with scales of 14.826 ms and 0.14826.
fn population() -> Population {
    let rows = [0.0, 1.0, 2.0, 3.0, 4.0].map(|i| [10.0 * i, 0.1 * i]);
    let samples = samples(&gap_and_path(), &rows);
    Population::learn(&samples, &people(5, 1), Rules::default()).unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

#[test]
fn a_scale_is_the_spread_of_the_feature_in_its_own_unit() {
    let scale = |unit, values: &[f64]| scale_of(unit, values).unwrap().unwrap();
    assert!(close(
        scale(Milliseconds, &[0., 10., 20., 30., 40.]),
        14.826
    ));
    assert!(close(scale(Ratio, &[0., 0.1, 0.2, 0.3, 0.4]), 0.14826));
    // One wild value changes nothing.
    assert!(close(
        scale(Milliseconds, &[0., 10., 20., 30., 9999.]),
        14.826
    ));
    // Most people are the same, so the standard deviation takes over.
    assert!(close(scale(Count, &[5., 5., 5., 5., 10.]), 2.0));
}

#[test]
fn a_tiny_spread_counts_as_the_smallest_difference_that_matters() {
    let steps = [0.0, 1.0, 2.0, 3.0, 4.0].map(|i| i * 1e-4);
    for unit in [
        Milliseconds,
        Count,
        PhysicalUnit::Pixels,
        PhysicalUnit::ScrollDelta,
    ] {
        assert_eq!(scale_of(unit, &steps).unwrap(), Some(1.0));
    }
    assert_eq!(scale_of(Ratio, &steps).unwrap(), Some(0.01));
    let flag = PhysicalUnit::BooleanFlag;
    assert_eq!(scale_of(flag, &steps).unwrap(), Some(0.01));
    let plain = scale_of(Dimensionless, &steps).unwrap().unwrap();
    assert!(close(plain, 1.4826e-4));
}

#[test]
fn a_feature_that_nobody_differs_in_is_left_out() {
    // These add up to a mean that is not exactly 0.1.
    assert_eq!(scale_of(Ratio, &[0.1; 7]).unwrap(), None);
    let rows = [[1.0, 0.5], [2.0, 0.5], [4.0, 0.5]];
    let fitted = samples(&gap_and_path(), &rows);
    let population = Population::learn(&fitted, &people(3, 1), Rules::default()).unwrap();
    assert_eq!(
        population.warnings(),
        [
            "the scales come from only 3 people, so they are rough; use at least 20",
            "these features do not vary between the people, so they are not used: 'path'",
        ]
    );
    let profile = population
        .enroll(&samples(&gap_and_path(), &[[1.0, 0.5]; 3]), Touch)
        .unwrap();
    let probe = samples(&gap_and_path(), &[[1.0, 0.9]; 3]);
    let found = population.compare(&profile, &probe, Touch).unwrap();
    assert_eq!((found.value, found.features), (0.0, 1));

    // One person cannot show how much people differ, however often they were recorded.
    let missing = |gap| vec![gap, Some(0.1)];
    let mut rows = vec![missing(Some(1.0)), missing(Some(9.0)), missing(None)];
    rows[2][1] = Some(0.9);
    let of_one = Samples::new(gap_and_path(), rows).unwrap();
    let names = ["a", "a", "b"].map(str::to_owned);
    let population = Population::learn(&of_one, &names, Rules::default()).unwrap();
    assert_eq!(population.scales()[0], None);
    assert!(population.scales()[1].is_some());
}

#[test]
fn a_population_of_twenty_people_needs_no_warning() {
    let warnings = |count: usize| {
        let rows: Vec<[f64; 2]> = (0..count).map(|i| [i as f64, i as f64]).collect();
        let fitted = samples(&gap_and_path(), &rows);
        let learnt = Population::learn(&fitted, &people(count, 1), Rules::default());
        learnt.unwrap().warnings().len()
    };
    assert_eq!((warnings(19), warnings(20)), (1, 0));
}

#[test]
fn a_ratio_counts_as_much_as_a_time() {
    let population = population();
    let profile = samples(&gap_and_path(), &[[100.0, 0.5]; 3]);
    let profile = population.enroll(&profile, MouseKeyboard).unwrap();
    let distance = |gap, path| {
        let probe = samples(&gap_and_path(), &[[gap, path]; 3]);
        population.compare(&profile, &probe, MouseKeyboard).unwrap()
    };
    let one = distance(100.0 + 14.826, 0.5 + 0.14826);
    assert!(close(one.value, 1.0) && one.features == 2);
    assert!(close(distance(100.0 + 14.826, 0.5).value, 0.5));
    assert!(close(distance(100.0, 0.5 - 0.14826).value, 0.5));
}

#[test]
fn a_population_needs_people_who_differ() {
    let two = samples(&gap_and_path(), &[[1.0, 0.1], [2.0, 0.2]]);
    let learn = |samples: &Samples, names: &[&str], rules: Rules| {
        let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        Population::learn(samples, &names, rules).unwrap_err()
    };
    let usual = Rules::default;
    assert_eq!(
        learn(&two, &["a", "a"], usual()),
        ContinuityError::OnePerson(1)
    );
    assert_eq!(
        learn(&two, &["a"], usual()).to_string(),
        "there are 2 samples but 1 names; name the person of every sample"
    );
    let none = Samples::new(gap_and_path(), vec![]).unwrap();
    assert_eq!(learn(&none, &[], usual()), ContinuityError::OnePerson(0));
    let same = samples(&gap_and_path(), &[[1.0, 0.1]; 2]);
    assert_eq!(
        learn(&same, &["a", "b"], usual()),
        ContinuityError::NothingVaries
    );
    let no_samples = Rules {
        min_samples: 0,
        ..usual()
    };
    assert_eq!(
        learn(&two, &["a", "b"], no_samples).to_string(),
        "min_samples must be at least 1"
    );
    let no_features = Rules {
        min_features: 0,
        ..usual()
    };
    assert_eq!(
        learn(&two, &["a", "b"], no_features).to_string(),
        "min_feature_overlap must be at least 1"
    );
}

#[test]
fn samples_are_checked_before_they_are_used() {
    let refused = |features: &[Feature], rows: Vec<Vec<Option<f64>>>| {
        let refused = Samples::new(features.to_vec(), rows).unwrap_err();
        refused.to_string()
    };
    assert_eq!(
        refused(&[], vec![]),
        "the samples need at least one feature"
    );
    let twice = [feature("gap", Count), feature("gap", Ratio)];
    assert_eq!(refused(&twice, vec![]), "the feature 'gap' is listed twice");
    let full = vec![Some(1.0), Some(0.5)];
    assert_eq!(
        refused(&gap_and_path(), vec![full.clone(), vec![Some(1.0)]]),
        "sample 2 has 1 values, but there are 2 features"
    );
    let huge = refused(&gap_and_path(), vec![full, vec![None, Some(-1e101)]]);
    assert!(huge.starts_with("sample 2 has -1"));
    assert!(huge.ends_with("for 'path', which is too large to be a measurement"));
}

#[test]
fn what_is_not_a_finite_number_is_missing() {
    let population = population();
    let usual = samples(&gap_and_path(), &[[10.0, 0.1]; 3]);
    let profile = population.enroll(&usual, MouseKeyboard).unwrap();
    for strange in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let rows = [[10.0, 0.1], [10.0, strange], [10.0, 0.1]];
        let probe = samples(&gap_and_path(), &rows);
        let found = population.compare(&profile, &probe, MouseKeyboard);
        let expected = Distance {
            value: 0.0,
            features: 1,
        };
        assert_eq!(found, Ok(expected));
        let nothing = samples(&gap_and_path(), &[[strange; 2]; 3]);
        assert_eq!(
            population.compare(&profile, &nothing, MouseKeyboard),
            Err(NoDistance::FewFeatures {
                shared: 0,
                needed: 1
            })
        );
    }
}

#[test]
fn a_profile_has_the_features_of_its_population() {
    let population = population();
    let enroll = |features: &[Feature]| {
        let earlier = samples(features, &[[1.0, 0.5]; 3]);
        population.enroll(&earlier, Touch).unwrap_err().to_string()
    };
    let [gap, path] = gap_and_path().try_into().unwrap();
    assert_eq!(
        enroll(&[path, gap.clone()]),
        "the samples have the features 'path', 'gap', but the population has 'gap', 'path'"
    );
    assert_eq!(
        enroll(&[gap, feature("path", Milliseconds)]),
        "the samples have 'path' in milliseconds, but the population has it in ratio"
    );
}

#[test]
fn a_profile_can_be_stored_and_put_together_again() {
    let population = population();
    let rows = vec![
        vec![Some(1.0), Some(0.5)],
        vec![Some(2.0), None],
        vec![Some(9.0), Some(0.7)],
    ];
    let earlier = Samples::new(gap_and_path(), rows).unwrap();
    let profile = population.enroll(&earlier, Touch).unwrap();
    assert_eq!(
        profile.medians(),
        [Some(2.0), None],
        "two paths are too few"
    );
    let medians = profile.medians().to_vec();
    let stored = Profile::new(gap_and_path(), medians, Touch).unwrap();
    assert_eq!(stored, profile);
    let short = Profile::new(gap_and_path(), vec![Some(1.0)], Touch).unwrap_err();
    assert_eq!(
        short.to_string(),
        "a profile needs one median for each of its 2 features (got 1)"
    );
    let strange = Profile::new(gap_and_path(), vec![Some(f64::NAN), None], Touch);
    assert_eq!(strange.unwrap().medians(), [None, None]);
}

#[test]
fn what_cannot_be_compared_gets_a_reason_and_no_distance() {
    let population = population();
    let usual = samples(&gap_and_path(), &[[10.0, 0.1]; 3]);
    let profile = population.enroll(&usual, MouseKeyboard).unwrap();
    let why = |probe: &Samples, mode| {
        let why = population.compare(&profile, probe, mode).unwrap_err();
        (why.kind(), why.to_string())
    };
    let unsupported = |reason: &str| (Missing::Unsupported, reason.to_owned());
    let insufficient = |reason: &str| (Missing::Insufficient, reason.to_owned());
    assert_eq!(
        why(&usual, Assisted),
        unsupported("unsupported_input_mode:assisted")
    );
    assert_eq!(
        why(&usual, Touch),
        unsupported("input_mode_differs_from_reference")
    );
    let [gap, path] = gap_and_path().try_into().unwrap();
    let swapped = samples(&[path.clone(), gap.clone()], &[[10.0, 0.1]; 3]);
    let renamed = samples(&[gap.clone(), feature("way", Ratio)], &[[10.0, 0.1]; 3]);
    let fewer = samples(std::slice::from_ref(&gap), &[[10.0]; 3]);
    for other in [swapped, renamed, fewer] {
        let expected = unsupported("features_differ_from_reference");
        assert_eq!(why(&other, MouseKeyboard), expected);
    }
    let counted = samples(&[feature("gap", Count), path], &[[10.0, 0.1]; 3]);
    assert_eq!(
        why(&counted, MouseKeyboard),
        unsupported("incompatible_feature_units")
    );
    let short = samples(&gap_and_path(), &[[10.0, 0.1]; 2]);
    assert_eq!(
        why(&short, MouseKeyboard),
        insufficient("probe_samples_2_below_min_3")
    );
    let empty = Samples::new(gap_and_path(), vec![vec![None; 2]; 3]).unwrap();
    assert_eq!(
        why(&empty, MouseKeyboard),
        insufficient("overlap_0_below_min_1")
    );

    // The scales of one population mean nothing to a profile with other features.
    let elsewhere = Profile::new(vec![gap], vec![Some(10.0)], MouseKeyboard).unwrap();
    let probe = samples(&[feature("gap", Milliseconds)], &[[10.0]; 3]);
    assert_eq!(
        population.compare(&elsewhere, &probe, MouseKeyboard),
        Err(NoDistance::OtherFeatures)
    );
}

/// Comparisons with a profile each, and one after the other if there are more.
fn compared(genuine: bool, distances: &[f64]) -> Vec<Comparison> {
    let distances = distances.iter().enumerate();
    let compared = distances.map(|(i, d)| Comparison::new(i.to_string(), genuine, Ok(*d)));
    compared.map(Result::unwrap).collect()
}

#[test]
fn a_threshold_uses_the_whole_limit_for_false_matches() {
    let mut others: Vec<f64> = (0..19).map(|i| f64::from(5 + i)).collect();
    others.push(2.0);
    let mut comparisons = compared(false, &others);
    comparisons.extend(compared(true, &[3.0]));
    let choose = |limit| choose_threshold(&comparisons, limit).unwrap();
    // One of twenty is exactly 5%.
    assert_eq!(choose(0.05).unwrap().distance, 3.0);
    assert_eq!(choose(0.049), None);
}

#[test]
fn the_strictest_threshold_wins_a_tie() {
    let mut comparisons = compared(false, &[2.0, 2.5, 4.0]);
    comparisons.extend(compared(true, &[1.0, 1.0, 1.5, 9.0]));
    let choose = |limit| choose_threshold(&comparisons, limit).unwrap();
    assert_eq!(choose(0.0).unwrap().distance, 1.5);
    assert_eq!(choose(0.9).unwrap().distance, 1.5);
    assert_eq!(choose(1.0).unwrap().distance, 9.0);
    let of_one_kind = |genuine| choose_threshold(&compared(genuine, &[1.0]), 1.0).unwrap();
    assert_eq!((of_one_kind(true), of_one_kind(false)), (None, None));
}

#[test]
fn a_limit_that_so_few_people_cannot_show_comes_with_a_warning() {
    let choose = |people: usize, limit| {
        let mut comparisons = compared(false, &vec![5.0; people]);
        comparisons.extend(compared(true, &[1.0]));
        let threshold = choose_threshold(&comparisons, limit).unwrap();
        threshold.unwrap().warning
    };
    assert_eq!(
        choose(10, 0.05).unwrap(),
        "with 10 enrolled profiles, nobody can show that at most 5% of strangers match: even \
         without any false match, it could be 25.9%; that takes at least 59 people"
    );
    assert!(choose(58, 0.05).is_some());
    assert_eq!(choose(59, 0.05), None);
    assert!(choose(500, 0.0).unwrap().ends_with("it could be 0.6%"));
    assert_eq!(choose(1, 1.0), None);

    // Many probes against one profile are not many people.
    let probe = |claimed: &str, genuine| Comparison::new(claimed.into(), genuine, Ok(1.0)).unwrap();
    let mut comparisons = vec![probe("one", false); 100];
    comparisons.extend([probe("one", true), probe("two", true)]);
    let threshold = choose_threshold(&comparisons, 1.0).unwrap().unwrap();
    assert_eq!(threshold.warning, None);
    let found = evaluate(&comparisons, 0.5).unwrap();
    assert_eq!((found.nonmate.scored, found.nonmate.people), (100, 1));
    assert_eq!((found.mate.scored, found.mate.people), (2, 2));
    assert!(found.warnings[0].starts_with("with 1 enrolled profile, nobody"));
    assert_eq!(found.false_match_interval, None);
}

#[test]
fn impossible_numbers_are_refused() {
    for distance in [-0.1, f64::NAN, f64::INFINITY] {
        let refused = Comparison::new("p".into(), true, Ok(distance)).unwrap_err();
        assert!(refused.to_string().starts_with("a distance or a threshold"));
        assert!(evaluate(&[], distance).is_err());
    }
    for limit in [-0.1, 1.1, f64::NAN] {
        let refused = choose_threshold(&[], limit).unwrap_err();
        assert!(refused.to_string().contains("a share from 0 to 1"));
    }
}

#[test]
fn an_evaluation_counts_every_probe() {
    let mut comparisons = Vec::new();
    for person in 0..60 {
        let mut add = |genuine, distance| {
            let claimed = format!("person {person:02}");
            comparisons.push(Comparison::new(claimed, genuine, distance).unwrap());
        };
        // Every tenth person is refused, and every twentieth stranger gets in once.
        add(true, Ok(if person % 10 == 0 { 2.5 } else { 2.0 }));
        add(false, Ok(if person % 20 == 0 { 1.0 } else { 3.0 }));
        add(false, Ok(3.0));
        add(false, Err(Missing::Insufficient));
    }
    let without = |claimed: &str, why| Comparison::new(claimed.into(), true, Err(why)).unwrap();
    comparisons.push(without("late", Missing::Unsupported));
    let found = evaluate(&comparisons, 2.0).unwrap();
    let mate = &found.mate;
    assert_eq!((mate.assigned, mate.scored, mate.people), (61, 60, 60));
    assert_eq!((mate.insufficient, mate.unsupported), (0, 1));
    assert_eq!((mate.matches, mate.nonmatches), (54, 6));
    assert_eq!(mate.rate, Some(0.9));
    let other = &found.nonmate;
    assert_eq!((other.assigned, other.scored, other.people), (180, 120, 60));
    assert_eq!((other.insufficient, other.unsupported), (60, 0));
    assert_eq!((other.matches, other.nonmatches), (3, 117));
    assert_eq!(other.rate, Some(0.025));
    assert_eq!(found.false_match_rate, Some(0.025));
    assert_eq!(found.false_nonmatch_rate, Some(0.1));
    assert_eq!(found.warnings, [""; 0]);

    let strangers: Vec<_> = (0..60).map(|i| (usize::from(i % 20 == 0), 2)).collect();
    let expected = grouped_interval(&strangers, 0.05).unwrap();
    assert_eq!(
        found.false_match_interval,
        Some([expected.lower, expected.upper])
    );
    let refused: Vec<_> = (0..60).map(|i| (usize::from(i % 10 == 0), 1)).collect();
    let expected = grouped_interval(&refused, 0.05).unwrap();
    assert_eq!(
        found.false_nonmatch_interval,
        Some([expected.lower, expected.upper])
    );
}

#[test]
fn an_evaluation_without_distances_says_so() {
    let found = evaluate(&[], 1.0).unwrap();
    assert_eq!(found.false_match_rate, None);
    assert_eq!(found.false_nonmatch_rate, None);
    assert_eq!(found.false_match_interval, None);
    assert_eq!(
        found.warnings,
        [
            "no genuine probe could be compared",
            "no probe of anyone else could be compared",
        ]
    );
}

/// The median by counting how many values lie on each side.
fn middle(values: &[f64]) -> f64 {
    let place = |value: &f64| {
        let below = values.iter().filter(|v| *v < value).count();
        let equal = values.iter().filter(|v| *v == value).count();
        (below, below + equal)
    };
    let at = |wanted: usize| {
        let there = values.iter().find(|value| {
            let (from, to) = place(value);
            (from..to).contains(&wanted)
        });
        *there.unwrap()
    };
    let n = values.len();
    (at((n - 1) / 2) + at(n / 2)) / 2.0
}

type Row = Vec<Option<f64>>;

fn column(rows: &[Row], column: usize) -> Vec<f64> {
    rows.iter().filter_map(|row| row[column]).collect()
}

fn session(rows: impl Into<prop::collection::SizeRange>) -> impl Strategy<Value = Vec<Row>> {
    let value = prop_oneof![1 => Just(None), 6 => (-200..200_i32).prop_map(|v| Some(f64::from(v)))];
    prop::collection::vec(prop::collection::vec(value, 3), rows)
}

proptest! {
    #[test]
    fn a_distance_is_the_average_gap_between_medians(
        others in session(6..30),
        earlier in session(0..8),
        later in session(0..8),
        min_samples in 1_usize..4,
        min_features in 1_usize..4,
    ) {
        let features = ["a", "b", "c"].map(|name| feature(name, Milliseconds)).to_vec();
        let samples = |rows: &[Row]| Samples::new(features.clone(), rows.to_vec()).unwrap();
        let names = people(others.len(), 1);
        let rules = Rules { min_samples, min_features, ..Rules::default() };
        // Six to thirty people who agree in everything are next to impossible.
        let population = Population::learn(&samples(&others), &names, rules);
        prop_assume!(population.is_ok());
        let population = population.unwrap();

        let mut gaps = Vec::new();
        for f in 0..3 {
            let of_others = column(&others, f);
            let distinct: BTreeSet<_> = of_others.iter().map(|v| *v as i64).collect();
            prop_assert_eq!(population.scales()[f].is_some(), distinct.len() > 1);
            let (before, after) = (column(&earlier, f), column(&later, f));
            if distinct.len() < 2 || before.len().min(after.len()) < min_samples {
                continue;
            }
            let centre = middle(&of_others);
            let mut scale = 1.4826 * middle(&of_others.iter().map(|v| (v - centre).abs()).collect::<Vec<_>>());
            if scale == 0.0 {
                let n = of_others.len() as f64;
                let mean = of_others.iter().sum::<f64>() / n;
                scale = (of_others.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
            }
            gaps.push((middle(&before) - middle(&after)).abs() / scale.max(1.0));
        }
        let profile = population.enroll(&samples(&earlier), Touch).unwrap();
        match population.compare(&profile, &samples(&later), Touch) {
            Ok(found) => {
                prop_assert_eq!(found.features, gaps.len());
                prop_assert!(gaps.len() >= min_features && later.len() >= min_samples);
                let expected = gaps.iter().sum::<f64>() / gaps.len() as f64;
                prop_assert!((found.value - expected).abs() < 1e-9 * (1.0 + expected));
            }
            Err(NoDistance::FewSamples { found, needed }) => {
                prop_assert_eq!((found, needed), (later.len(), min_samples));
                prop_assert!(found < needed);
            }
            Err(NoDistance::FewFeatures { shared, needed }) => {
                prop_assert_eq!((shared, needed), (gaps.len(), min_features));
                prop_assert!(shared < needed);
            }
            Err(other) => prop_assert!(false, "{}", other),
        }
    }

    #[test]
    fn a_threshold_is_the_best_of_all(
        mates in prop::collection::vec(0..12_u8, 0..15),
        others in prop::collection::vec(0..12_u8, 0..15),
        limit in prop_oneof![Just(0.0), Just(0.2), Just(0.5), 0.0..=1.0],
    ) {
        let wide = |values: &[u8]| values.iter().map(|v| f64::from(*v)).collect::<Vec<_>>();
        let (mates, others) = (wide(&mates), wide(&others));
        let mut comparisons = compared(true, &mates);
        comparisons.extend(compared(false, &others));
        let matched = |group: &[f64], cut| group.iter().filter(|d| **d <= cut).count();
        // More matches are better, and then a smaller threshold.
        let allowed = (0..12).map(f64::from).filter(|cut| {
            !others.is_empty() && matched(&others, *cut) as f64 / others.len() as f64 <= limit
        });
        let best = allowed
            .filter(|cut| matched(&mates, *cut) > 0)
            .max_by(|a, b| matched(&mates, *a).cmp(&matched(&mates, *b)).then(b.total_cmp(a)));
        let found = choose_threshold(&comparisons, limit).unwrap();
        prop_assert_eq!(found.map(|threshold| threshold.distance), best);
    }
}
