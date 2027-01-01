//! Scores the trained models on the trials that were kept for it.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::text::with_examples;
use halbrand_anor::{read_stored_json, shortened, LONGEST_TEXT};
use halbrand_bundle::Contents;
use halbrand_hollin::{
    Design, EstimatorName, EvaluationReport, FitReport, LeftOutTrial, SealedTest, StoredModel,
    TestRequest, TestSet, WithdrawnTrial,
};
use halbrand_westfold::{check_splits_until, SplitRole, AGENT_RESERVED, AGENT_UNKNOWN};
use serde::de::DeserializeOwned;

use crate::error::{Error, Result};
use crate::features;
use crate::fit::{records, settings};
use crate::plan;
use crate::study::{ids, Study};
use crate::tables::{self, Trial};

/// Which model to test.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TestOptions {
    /// The only model to score. Without a name, all trained models are scored, and the one that was
    /// selected in training counts.
    pub model: Option<EstimatorName>,
}

impl Study {
    /// Scores the trained models on the sealed test trials.
    ///
    /// The study keeps a record of every such look at the test set, and the report says how many
    /// there were.
    pub fn test(&self, options: &TestOptions) -> Result<EvaluationReport> {
        self.stop.check()?;
        let mut contents = self.bundle.load()?;
        let fit = self.bundle.read_report("fit.json")?;
        contents.uses("report/fit.json", &fit)?;
        let fit: FitReport = parsed("fit.json", &fit)?;
        // Runs may have finished, or been lost, since the last plan.
        let plan = tables::with_design(&contents, |tables| {
            check_splits_until(tables, self.stop.flag())
        })?;
        let names = fit.models.keys().copied();
        let names: Vec<EstimatorName> = names
            .filter(|name| options.model.is_none_or(|chosen| chosen == *name))
            .collect();
        let (models, made_from) = self.stored_models(&mut contents, &names)?;

        let study = &contents.study;
        let joined = tables::join(&contents)?;
        let first_test = contents.manifest.first_test_trials();
        let is_in_first = |t: &Trial| first_test.is_some_and(|first| first.contains(t.id()));
        // One that was left out before it was withdrawn still leaves a gap in the first test.
        let (withdrawn, tested): (Vec<&Trial>, Vec<&Trial>) = joined
            .iter()
            .filter(|t| t.is_sealed() || (t.withdrawn && is_in_first(t)))
            .partition(|t| t.withdrawn);
        let development = joined
            .iter()
            .filter(|t| !t.withdrawn && t.is_for_training());
        let development: Vec<&Trial> = development.collect();
        let trained_on = features::events(&contents, &development, &self.stop)?;
        let sealed_test = SealedTest::new(TestRequest {
            settings: settings(study),
            design: Design::from(plan.report.clone()),
            models,
            chosen: options.model,
            trials: self.with_features(&contents, &tested, &fit.cutoff, false)?,
            withdrawn: withdrawn
                .into_iter()
                .map(|trial| WithdrawnTrial {
                    block_id: trial.plan.block_id.clone(),
                    outsider: trial.is_outsider(),
                })
                .collect(),
            development: records(&development, &trained_on, &self.stop)?,
            made_from,
            fit,
        })?;
        let mut sources = ids(tested.iter().map(|t| t.id()));
        sources.extend(names.iter().map(|name| format!("model/{name}")));
        let sealed = ids(tested.iter().map(|t| t.id()));
        let planned = joined.iter().map(|trial| LeftOutTrial {
            trial_id: trial.id().to_owned(),
            block_id: trial.plan.block_id.clone(),
            outsider: trial.is_outsider(),
        });
        let planned: Vec<LeftOutTrial> = planned.collect();
        let excluded = excluded_by_hand(&contents);
        let without_a_row = withdrawn_without_a_row(&contents);
        let opened_with = names.iter().map(ToString::to_string).collect();
        self.stop.check()?;

        // One change, so that nobody sees a result that the study keeps no record of.
        self.bundle.store(&mut contents, |update| {
            plan::store(update, &plan)?;
            let opened = update.open_test(&opened_with, sealed)?;
            // The report names them.
            sources.extend(opened.left_out.iter().cloned());
            let mut report = sealed_test.run(TestSet {
                times_opened: opened.times_opened,
                other_models_tested_before: opened.other_models_tested_before,
                excluded,
                left_out: find(planned, opened.left_out)?,
                added: opened.added,
            })?;
            report.warnings.extend(without_a_row);
            self.stop.check()?;
            update.report("evaluation.json", &report, &sources)?;
            Ok(report)
        })
    }

    /// The files of some models, and the trials that they were made from.
    fn stored_models(
        &self,
        contents: &mut Contents,
        names: &[EstimatorName],
    ) -> Result<(BTreeMap<EstimatorName, StoredModel>, BTreeSet<String>)> {
        let mut models = BTreeMap::new();
        let mut made_from = BTreeSet::new();
        for &name in names {
            let text = self.bundle.read_model(name.as_str())?;
            let sha256 = contents.uses(&format!("model/{name}.json"), &text)?;
            let origin = contents.ledger.graph.get(&format!("model/{name}"));
            let origin = origin.filter(|node| !node.parents.is_empty());
            let origin = origin.ok_or_else(|| Error::UnknownOrigin(name.to_string()))?;
            made_from.extend(origin.parents.iter().cloned());
            let model = StoredModel {
                file: parsed(&format!("model/{name}.json"), &text)?,
                sha256,
            };
            models.insert(name, model);
        }
        Ok((models, made_from))
    }
}

/// How many test trials the user leaves out. Halbrand itself leaves out outsiders whose agent is
/// unknown or belongs to another part.
fn excluded_by_hand(contents: &Contents) -> usize {
    let rows = contents.tables.splits.iter().filter(|row| {
        let is_test = matches!(row.role, SplitRole::Test | SplitRole::OutsiderTest);
        let reason = row.excluded_reason.as_deref();
        let by_hand = reason.is_some_and(|why| ![AGENT_UNKNOWN, AGENT_RESERVED].contains(&why));
        is_test && by_hand && !contents.withdrawn.contains(&row.trial_id)
    });
    rows.count()
}

/// Only its row says which block a withdrawn trial belongs to.
fn withdrawn_without_a_row(contents: &Contents) -> Option<String> {
    let rows = &contents.tables.assignments;
    let mut gone: BTreeSet<&String> = contents.manifest.first_test_trials()?.iter().collect();
    gone.retain(|trial| contents.ledger.is_withdrawn(trial));
    for row in rows {
        gone.remove(&row.trial_id);
    }
    let (trials, have) = match gone.len() {
        0 => return None,
        1 => ("1 withdrawn trial".to_owned(), "has"),
        many => (format!("{many} withdrawn trials"), "have"),
    };
    Some(format!(
        "{trials} of the first test {have} no row in assignments.parquet any more, so a block can \
         pass although it is incomplete; confirm on new trials"
    ))
}

/// Finds trials by their ID among all that are planned.
fn find(planned: Vec<LeftOutTrial>, wanted: Vec<String>) -> Result<Vec<LeftOutTrial>> {
    let mut gone: BTreeSet<String> = wanted.into_iter().collect();
    let found = planned.into_iter().filter(|t| gone.remove(&t.trial_id));
    let found: Vec<LeftOutTrial> = found.collect();
    if gone.is_empty() {
        return Ok(found);
    }
    // Whoever edits the manifest can put any text there.
    let gone: Vec<String> = gone
        .iter()
        .map(|trial| shortened(trial, LONGEST_TEXT))
        .collect();
    let gone = with_examples(&gone, "trial");
    Err(Error::TestTrialsGone(gone))
}

/// Reads a file of an earlier step.
fn parsed<T: DeserializeOwned>(file: &str, text: &str) -> Result<T> {
    read_stored_json(text).map_err(|problem| {
        Error::Outdated(format!(
            "{file} is from another version of Halbrand, or was not written by it; run fit again \
             ({problem})"
        ))
    })
}
