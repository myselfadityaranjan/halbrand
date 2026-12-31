use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::error::{AnorError, AnorResult};

/// A run, a participant, or something that was made from runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactNode {
    /// The run, participant, model or report.
    pub artifact_id: String,
    /// What it is, such as `trial`, `participant`, `model` or `report`.
    pub kind: String,
    /// What it was made from.
    pub parents: Vec<String>,
    /// Whether it was withdrawn, or made from something that was.
    #[serde(default)]
    pub revoked: bool,
}

/// What a study keeps about a withdrawal, or about a deletion.
///
/// For a deletion, `record_id` is `*`, `reason` is `delete_withdrawn`, `affected_artifacts` names
/// the models and reports that were deleted, and `action` says how many trials lost their data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithdrawalAuditEntry {
    /// The run or the participant.
    pub record_id: String,
    /// The reason that was given.
    pub reason: String,
    /// The models and reports that may no longer be used. For a participant also their runs, until
    /// their data is deleted.
    pub affected_artifacts: Vec<String>,
    /// What has to follow, as a code: `delete_derived_artifacts`, or
    /// `delete_views_and_trigger_retraining_review` if a model is among them.
    pub action: String,
}

/// Everything that was made from a record that someone withdrew.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithdrawalImpact {
    /// The run or the participant.
    pub record_id: String,
    /// The models and reports that may no longer be used. For a participant also their runs.
    pub tainted_artifacts: Vec<String>,
    /// Whether a model is among them.
    pub requires_retraining: bool,
    /// What the study keeps about the withdrawal.
    pub audit_entry: WithdrawalAuditEntry,
}

/// What every model and report was made from, down to the runs and their participants.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactLineageGraph {
    nodes: BTreeMap<String, ArtifactNode>,
    children: BTreeMap<String, BTreeSet<String>>,
}

impl ArtifactLineageGraph {
    /// A graph that knows nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a source record or derived artifact with its upstream parents.
    /// Registering an artifact again replaces it, along with its old parents.
    pub fn register(
        &mut self,
        artifact_id: impl Into<String>,
        kind: impl Into<String>,
        parents: Vec<String>,
    ) {
        let id = artifact_id.into();
        if let Some(old) = self.nodes.get(&id) {
            for p in &old.parents {
                if let Some(children) = self.children.get_mut(p) {
                    children.remove(&id);
                    if children.is_empty() {
                        self.children.remove(p);
                    }
                }
            }
        }
        for p in &parents {
            self.children
                .entry(p.clone())
                .or_default()
                .insert(id.clone());
        }
        self.nodes.insert(
            id.clone(),
            ArtifactNode {
                artifact_id: id,
                kind: kind.into(),
                parents,
                revoked: false,
            },
        );
    }

    /// Finds all transitive downstream artifacts derived from `source_id`.
    pub fn descendants(&self, source_id: &str) -> Vec<String> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        if let Some(direct) = self.children.get(source_id) {
            for child in direct {
                if visited.insert(child.clone()) {
                    queue.push_back(child.clone());
                }
            }
        }
        while let Some(curr) = queue.pop_front() {
            if let Some(next_children) = self.children.get(&curr) {
                for next in next_children {
                    if visited.insert(next.clone()) {
                        queue.push_back(next.clone());
                    }
                }
            }
        }
        visited.into_iter().collect()
    }

    /// Marks `source_id` and all transitive descendants as revoked, returning the full impact.
    pub(crate) fn mark_revoked(&mut self, source_id: &str) -> Vec<String> {
        if let Some(node) = self.nodes.get_mut(source_id) {
            node.revoked = true;
        }
        let tainted = self.descendants(source_id);
        for id in &tainted {
            if let Some(node) = self.nodes.get_mut(id) {
                node.revoked = true;
            }
        }
        tainted
    }

    /// Returns whether an artifact or source record is revoked.
    pub(crate) fn is_revoked(&self, artifact_id: &str) -> bool {
        self.nodes.get(artifact_id).is_some_and(|n| n.revoked)
    }

    /// Returns the node metadata if registered.
    pub fn get(&self, artifact_id: &str) -> Option<&ArtifactNode> {
        self.nodes.get(artifact_id)
    }

    /// Whether anything is known about `id`, if only that something was made from it.
    #[must_use]
    pub fn mentions(&self, id: &str) -> bool {
        self.nodes.contains_key(id) || self.children.contains_key(id)
    }

    /// Every revoked record and artifact, in order of its id.
    pub fn revoked(&self) -> impl Iterator<Item = &ArtifactNode> {
        self.nodes.values().filter(|node| node.revoked)
    }
}

/// What every artifact was made from, and which records were withdrawn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithdrawalLedger {
    /// What everything was made from.
    pub graph: ArtifactLineageGraph,
    /// The runs and participants that were withdrawn, with the reason for each.
    pub revoked_reasons: BTreeMap<String, String>,
    /// Every withdrawal and deletion, the oldest first.
    pub audit_log: Vec<WithdrawalAuditEntry>,
}

/// All that stays of the reasons once the data is deleted. They can hold a name or an address.
const WITHDRAWN: &str = "withdrawn";

/// The kind of a node that stands for a trial.
pub const TRIAL: &str = "trial";

impl WithdrawalLedger {
    /// A ledger without any entry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets whose the withdrawn trials were and why anyone withdrew, because their data is
    /// deleted. All that was withdrawn stays withdrawn, so that nobody adds the data again.
    pub fn forget(&mut self, trials: &BTreeSet<String>) {
        // A trial that has no row in any table can still be here.
        let known = self.graph.revoked().filter(|node| node.kind == TRIAL);
        let known = known.map(|node| node.artifact_id.clone());
        let trials: BTreeSet<String> = known.chain(trials.iter().cloned()).collect();
        for trial in &trials {
            self.graph.register(trial, TRIAL, Vec::new());
            // Nothing else says from now on that the trial was withdrawn.
            self.revoked_reasons
                .insert(trial.clone(), WITHDRAWN.to_owned());
            self.graph.mark_revoked(trial);
        }
        for reason in self.revoked_reasons.values_mut() {
            WITHDRAWN.clone_into(reason);
        }
        for entry in &mut self.audit_log {
            if self.revoked_reasons.contains_key(&entry.record_id) {
                WITHDRAWN.clone_into(&mut entry.reason);
            }
            entry.affected_artifacts.retain(|id| !trials.contains(id));
        }
    }

    /// Registers an artifact, which starts out revoked if it or any parent already is.
    pub fn register(&mut self, artifact_id: &str, kind: &str, parents: Vec<String>) {
        let revoked = self.revoked_reasons.contains_key(artifact_id)
            || parents.iter().any(|p| self.ensure_permitted(p).is_err());
        self.graph.register(artifact_id, kind, parents);
        if revoked {
            self.graph.mark_revoked(artifact_id);
        }
    }

    /// Revokes a participant or trial record, taints all derived artifacts, blocks future use,
    /// and logs the required deletion or retraining review action.
    pub fn revoke(
        &mut self,
        record_id: impl Into<String>,
        reason: impl Into<String>,
    ) -> WithdrawalImpact {
        let id = record_id.into();
        let why = reason.into();
        self.revoked_reasons.insert(id.clone(), why.clone());
        let tainted = self.graph.mark_revoked(&id);
        let requires_retraining = tainted.iter().any(|art_id| {
            self.graph
                .get(art_id)
                .is_some_and(|n| n.kind == "model" || n.kind == "reference_template")
        });
        let action = if requires_retraining {
            "delete_views_and_trigger_retraining_review".to_string()
        } else {
            "delete_derived_artifacts".to_string()
        };
        let audit_entry = WithdrawalAuditEntry {
            record_id: id.clone(),
            reason: why,
            affected_artifacts: tainted.clone(),
            action,
        };
        self.audit_log.push(audit_entry.clone());
        WithdrawalImpact {
            record_id: id,
            tainted_artifacts: tainted,
            requires_retraining,
            audit_entry,
        }
    }

    /// Whether this ledger still says everything that `older` does. All that may change about an
    /// entry is that it becomes revoked.
    #[must_use]
    pub fn keeps(&self, older: &Self) -> bool {
        let keeps_node = |(id, old): (&String, &ArtifactNode)| {
            self.graph.nodes.get(id).is_some_and(|new| {
                let revoked = new.revoked;
                *new == ArtifactNode {
                    revoked,
                    ..old.clone()
                } && (revoked || !old.revoked)
            })
        };
        let mut reasons = older.revoked_reasons.iter();
        self.audit_log.starts_with(&older.audit_log)
            && reasons.all(|(id, why)| self.revoked_reasons.get(id) == Some(why))
            && older.graph.nodes.iter().all(keeps_node)
    }

    /// Adds what follows from the entries, so that a withdrawal reaches an entry that someone
    /// wrote by hand.
    #[must_use]
    pub fn completed(mut self) -> Self {
        for (id, node) in &mut self.graph.nodes {
            node.artifact_id.clone_from(id);
            for parent in &node.parents {
                let children = self.graph.children.entry(parent.clone()).or_default();
                children.insert(id.clone());
            }
        }
        for id in self.revoked_reasons.keys() {
            self.graph.mark_revoked(id);
        }
        self
    }

    /// Whether a record was withdrawn, by itself or through something it was made from.
    #[must_use]
    pub fn is_withdrawn(&self, id: &str) -> bool {
        self.revoked_reasons.contains_key(id) || self.graph.is_revoked(id)
    }

    /// Guard checked prior to scoring, enrollment, or training ingestion.
    pub fn ensure_permitted(&self, record_or_artifact_id: &str) -> AnorResult<()> {
        if self.is_withdrawn(record_or_artifact_id) {
            let record_id = record_or_artifact_id.to_owned();
            return Err(AnorError::WithdrawnRecord { record_id });
        }
        Ok(())
    }
}
