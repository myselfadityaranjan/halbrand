//! Which blocks are worth completing at given prices: a smallest cut, found by a largest flow.
//!
//! Giving up a block costs its reward, and using a bundle costs its price. The blocks and bundles
//! form a network from a source, through the blocks and the bundles they need, to a sink. Its
//! largest flow equals the least total cost, so any flow proves a lower bound.

use crate::reduce::Block;

/// Larger than any amount that can flow.
pub(crate) const UNLIMITED: i64 = i64::MAX / 8;

const UNSEEN: u32 = u32::MAX;

/// The fixed shape of the network, and scratch space. Blocks come first, then bundles.
pub(crate) struct Network {
    blocks: usize,
    bundles: usize,
    /// Edges from block `b` are `first_edge[b]..first_edge[b + 1]`, each to bundle `head[edge]`.
    first_edge: Vec<usize>,
    head: Vec<usize>,
    /// Edges into bundle `n` are `back[first_back[n]..first_back[n + 1]]`, with their blocks.
    first_back: Vec<usize>,
    back: Vec<(usize, usize)>,
    level: Vec<u32>,
    queue: Vec<usize>,
    next: Vec<usize>,
    /// Edges looked at since the last [`Network::take_steps`].
    steps: usize,
}

/// A flow, which can be raised further after its limits are relaxed.
#[derive(Clone)]
pub(crate) struct Flow {
    /// What each block could still send.
    supply: Vec<i64>,
    /// What each bundle could still take.
    room: Vec<i64>,
    sent: Vec<i64>,
    /// Bundles that must be used.
    forced: Vec<bool>,
    /// Blocks that cannot be completed.
    lost: Vec<bool>,
    /// Bundles used by the smallest of the best cuts.
    smallest: Vec<bool>,
    pub value: i64,
}

impl Flow {
    pub fn force(&mut self, bundle: usize) {
        self.forced[bundle] = true;
    }

    pub fn forbid(&mut self, bundle: usize) {
        self.room[bundle] = UNLIMITED;
    }

    pub fn smallest(&self) -> &[bool] {
        &self.smallest
    }
}

impl Network {
    pub fn new(blocks: &[Block], bundles: usize) -> Self {
        let mut first_edge = vec![0];
        let mut head = Vec::new();
        let mut into = vec![Vec::new(); bundles];
        for (b, block) in blocks.iter().enumerate() {
            for &n in &block.needs {
                into[n].push((head.len(), b));
                head.push(n);
            }
            first_edge.push(head.len());
        }
        let mut first_back = vec![0];
        let mut back = Vec::new();
        for edges in into {
            back.extend(edges);
            first_back.push(back.len());
        }
        let nodes = blocks.len() + bundles;
        Self {
            blocks: blocks.len(),
            bundles,
            first_edge,
            head,
            first_back,
            back,
            level: vec![UNSEEN; nodes],
            queue: Vec::with_capacity(nodes),
            next: vec![0; nodes],
            steps: 0,
        }
    }

    pub fn edges(&self) -> usize {
        self.head.len()
    }

    pub fn take_steps(&mut self) -> usize {
        std::mem::take(&mut self.steps)
    }

    /// A flow with nothing sent yet. A lost block gives its whole reward away.
    pub fn start(
        &self,
        rewards: Vec<i64>,
        prices: Vec<i64>,
        forced: Vec<bool>,
        lost: Vec<bool>,
    ) -> Flow {
        let mut supply = rewards;
        let mut value = 0;
        for (reward, _) in supply.iter_mut().zip(&lost).filter(|(_, &lost)| lost) {
            value += std::mem::take(reward);
        }
        Flow {
            supply,
            room: prices,
            sent: vec![0; self.head.len()],
            forced,
            lost,
            smallest: vec![false; self.bundles],
            value,
        }
    }

    /// Sends as much as possible (Dinic's algorithm).
    pub fn fill(&mut self, flow: &mut Flow) {
        while self.levels(flow) {
            self.next[..self.blocks].copy_from_slice(&self.first_edge[..self.blocks]);
            self.next[self.blocks..].copy_from_slice(&self.first_back[..self.bundles]);
            for block in 0..self.blocks {
                if flow.supply[block] > 0 {
                    self.push_from(flow, block);
                }
            }
            for bundle in 0..self.bundles {
                if flow.forced[bundle] {
                    self.push_from(flow, self.blocks + bundle);
                }
            }
        }
        for bundle in 0..self.bundles {
            flow.smallest[bundle] = self.level[self.blocks + bundle] != UNSEEN;
        }
    }

    /// Distances from the source. False if the sink is out of reach, so the flow is as large as
    /// it gets.
    fn levels(&mut self, flow: &Flow) -> bool {
        self.level.fill(UNSEEN);
        self.queue.clear();
        for block in 0..self.blocks {
            if flow.supply[block] > 0 {
                self.level[block] = 0;
                self.queue.push(block);
            }
        }
        for bundle in 0..self.bundles {
            if flow.forced[bundle] {
                self.level[self.blocks + bundle] = 0;
                self.queue.push(self.blocks + bundle);
            }
        }
        let mut sink = UNSEEN;
        let mut at = 0;
        while let Some(&node) = self.queue.get(at) {
            at += 1;
            let level = self.level[node];
            if level >= sink {
                break;
            }
            if self.room(flow, node) > 0 {
                sink = level;
                continue;
            }
            let (from, to) = self.arcs(node);
            self.steps += to - from + 1;
            for arc in from..to {
                if let Some(other) = self.open_arc(flow, node, arc) {
                    if self.level[other] == UNSEEN {
                        self.level[other] = level + 1;
                        self.queue.push(other);
                    }
                }
            }
        }
        sink != UNSEEN
    }

    /// What a node can hand to the sink.
    fn room(&self, flow: &Flow, node: usize) -> i64 {
        let bundle = node.checked_sub(self.blocks);
        bundle.map_or(0, |bundle| flow.room[bundle])
    }

    fn arcs(&self, node: usize) -> (usize, usize) {
        if node < self.blocks {
            (self.first_edge[node], self.first_edge[node + 1])
        } else {
            let bundle = node - self.blocks;
            (self.first_back[bundle], self.first_back[bundle + 1])
        }
    }

    /// Where an arc leads if it can carry more. A bundle can only return what it was sent.
    fn open_arc(&self, flow: &Flow, node: usize, arc: usize) -> Option<usize> {
        if node < self.blocks {
            Some(self.blocks + self.head[arc])
        } else {
            let (edge, block) = self.back[arc];
            (flow.sent[edge] > 0).then_some(block)
        }
    }

    /// Follows shortest paths from one source until it runs dry or no path is left.
    fn push_from(&mut self, flow: &mut Flow, source: usize) {
        let mut path = vec![source];
        while let Some(&node) = path.last() {
            if self.room(flow, node) > 0 {
                let kept = self.send(flow, &path);
                path.truncate(kept);
                continue;
            }
            let (_, end) = self.arcs(node);
            let onward = (self.next[node]..end).find_map(|arc| {
                let other = self.open_arc(flow, node, arc)?;
                (self.level[other] == self.level[node] + 1).then_some((arc, other))
            });
            let stop = onward.map_or(end, |(arc, _)| arc);
            self.steps += stop - self.next[node] + 1;
            self.next[node] = stop;
            match onward {
                Some((_, other)) => path.push(other),
                None => {
                    path.pop();
                    if let Some(&before) = path.last() {
                        self.next[before] += 1;
                    }
                }
            }
        }
    }

    /// Sends along a path to a bundle with room, and says how many of its nodes can still be
    /// reached.
    fn send(&mut self, flow: &mut Flow, path: &[usize]) -> usize {
        self.steps += path.len();
        let source = path[0];
        let last = path[path.len() - 1] - self.blocks;
        let mut amount = flow.room[last];
        if source < self.blocks {
            amount = amount.min(flow.supply[source]);
        }
        for &node in &path[..path.len() - 1] {
            if node >= self.blocks {
                amount = amount.min(flow.sent[self.back[self.next[node]].0]);
            }
        }
        let mut kept = path.len();
        for (i, &node) in path[..path.len() - 1].iter().enumerate().rev() {
            if node < self.blocks {
                flow.sent[self.next[node]] += amount;
            } else {
                let edge = self.back[self.next[node]].0;
                flow.sent[edge] -= amount;
                if flow.sent[edge] == 0 {
                    kept = i + 1;
                }
            }
        }
        if source < self.blocks {
            flow.supply[source] -= amount;
            if flow.supply[source] == 0 {
                kept = 0;
            }
        }
        flow.room[last] -= amount;
        flow.value += amount;
        kept
    }

    /// Bundles used by the largest of the best cuts: those needed by blocks that cannot reach the
    /// sink.
    pub fn largest(&mut self, flow: &Flow) -> Vec<bool> {
        let mut reaches = flow.lost.clone();
        reaches.extend(flow.room.iter().map(|&room| room > 0));
        let mut stack: Vec<usize> = (0..reaches.len()).filter(|&n| reaches[n]).collect();
        while let Some(node) = stack.pop() {
            let (from, to) = self.arcs(node);
            self.steps += to - from + 1;
            for arc in from..to {
                // Against the direction of flow: a bundle is reached from every block that needs
                // it, and a block from every bundle it has sent something to.
                let other = if node >= self.blocks {
                    self.back[arc].1
                } else if flow.sent[arc] > 0 {
                    self.blocks + self.head[arc]
                } else {
                    continue;
                };
                if !reaches[other] {
                    reaches[other] = true;
                    stack.push(other);
                }
            }
        }
        let mut used = flow.forced.clone();
        for block in (0..self.blocks).filter(|&b| !reaches[b]) {
            for edge in self.first_edge[block]..self.first_edge[block + 1] {
                used[self.head[edge]] = true;
            }
        }
        used
    }
}
