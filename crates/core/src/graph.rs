//! Centrality on a small, unweighted, undirected graph.
//!
//! Each routine matches the rustworkx one the project used before, except that
//! slow convergence gives the best estimate so far instead of no answer.

use std::collections::VecDeque;

/// Separate groups of almost equal weight need a few hundred iterations: the
/// closer the two largest eigenvalues, the slower.
const MAX_ITERATIONS: usize = 1000;
const TOLERANCE: f64 = 1e-6;
const DAMPING: f64 = 0.85;

/// Neighbour lists indexed by node.
#[derive(Default)]
pub(crate) struct Graph {
    neighbors: Vec<Vec<usize>>,
}

impl Graph {
    pub fn add_node(&mut self) -> usize {
        self.neighbors.push(Vec::new());
        self.neighbors.len() - 1
    }

    /// Adds an undirected edge. Callers must not add the same edge twice.
    pub fn add_edge(&mut self, a: usize, b: usize) {
        self.neighbors[a].push(b);
        self.neighbors[b].push(a);
    }

    fn len(&self) -> usize {
        self.neighbors.len()
    }

    /// Share of shortest paths through each node, by Brandes' algorithm.
    pub fn betweenness(&self) -> Vec<f64> {
        let n = self.len();
        let mut score = vec![0.0; n];
        if n < 3 {
            return score;
        }
        for source in 0..n {
            let mut distance = vec![usize::MAX; n];
            let mut paths = vec![0.0; n];
            let mut visited = Vec::with_capacity(n);
            let mut queue = VecDeque::from([source]);
            distance[source] = 0;
            paths[source] = 1.0;
            while let Some(v) = queue.pop_front() {
                visited.push(v);
                for &w in &self.neighbors[v] {
                    if distance[w] == usize::MAX {
                        distance[w] = distance[v] + 1;
                        queue.push_back(w);
                    }
                    if distance[w] == distance[v] + 1 {
                        paths[w] += paths[v];
                    }
                }
            }

            let mut dependency = vec![0.0; n];
            for &w in visited.iter().rev() {
                for &v in &self.neighbors[w] {
                    if distance[v] + 1 == distance[w] {
                        dependency[v] += paths[v] / paths[w] * (1.0 + dependency[w]);
                    }
                }
                if w != source {
                    score[w] += dependency[w];
                }
            }
        }
        // Every pair is counted from both ends, which cancels the usual 1/2.
        let pairs = ((n - 1) * (n - 2)) as f64;
        score.iter_mut().for_each(|s| *s /= pairs);
        score
    }

    /// Eigenvector centrality with unit L2 norm.
    ///
    /// Iterates on A + I. Plain A oscillates forever on many bipartite graphs,
    /// such as a star.
    pub fn eigenvector(&self) -> Vec<f64> {
        let n = self.len();
        let mut x = vec![1.0; n];
        for _ in 0..MAX_ITERATIONS {
            let last = x.clone();
            for (node, neighbors) in self.neighbors.iter().enumerate() {
                for &other in neighbors {
                    x[other] += last[node];
                }
            }
            let norm = x.iter().map(|v| v * v).sum::<f64>().sqrt();
            x.iter_mut().for_each(|v| *v /= norm);
            if change(&x, &last) < n as f64 * TOLERANCE {
                break;
            }
        }
        x
    }

    /// PageRank summing to 1.
    ///
    /// Callers must not leave nodes without edges.
    pub fn pagerank(&self) -> Vec<f64> {
        let n = self.len();
        let uniform = 1.0 / n as f64;
        let mut rank = vec![uniform; n];
        for _ in 0..MAX_ITERATIONS {
            let last = rank;
            rank = vec![(1.0 - DAMPING) * uniform; n];
            for (node, neighbors) in self.neighbors.iter().enumerate() {
                for &other in neighbors {
                    rank[other] += DAMPING * last[node] / neighbors.len() as f64;
                }
            }
            if change(&rank, &last) < n as f64 * TOLERANCE {
                break;
            }
        }
        rank
    }

    /// Connected components, each with its nodes in ascending order.
    pub fn components(&self) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.len()];
        let mut components = Vec::new();
        for start in 0..self.len() {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut members = vec![start];
            let mut next = 0;
            while let Some(&node) = members.get(next) {
                next += 1;
                for &other in &self.neighbors[node] {
                    if !seen[other] {
                        seen[other] = true;
                        members.push(other);
                    }
                }
            }
            members.sort_unstable();
            components.push(members);
        }
        components
    }
}

fn change(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(nodes: usize, edges: &[(usize, usize)]) -> Graph {
        let mut graph = Graph::default();
        for _ in 0..nodes {
            graph.add_node();
        }
        for &(a, b) in edges {
            graph.add_edge(a, b);
        }
        graph
    }

    fn assert_close(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-4, "{got:?} != {want:?}");
        }
    }

    #[test]
    fn empty_graph_has_no_scores() {
        let g = graph(0, &[]);
        assert!(g.betweenness().is_empty());
        assert!(g.eigenvector().is_empty());
        assert!(g.pagerank().is_empty());
        assert!(g.components().is_empty());
    }

    #[test]
    fn hub_of_a_star_lies_on_every_path() {
        let g = graph(4, &[(0, 1), (0, 2), (0, 3)]);
        assert_close(&g.betweenness(), &[1.0, 0.0, 0.0, 0.0]);
        let leaf = 1.0 / 6f64.sqrt();
        assert_close(&g.eigenvector(), &[0.5f64.sqrt(), leaf, leaf, leaf]);
        let rank = g.pagerank();
        assert!((rank.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(rank[0] > rank[1]);
    }

    #[test]
    fn middle_of_the_shortest_chain_lies_on_its_only_path() {
        let chain = graph(3, &[(0, 1), (1, 2)]);
        assert_close(&chain.betweenness(), &[0.0, 1.0, 0.0]);
    }

    #[test]
    fn betweenness_splits_equal_paths() {
        let square = graph(4, &[(0, 1), (1, 2), (2, 3), (3, 0)]);
        assert_close(&square.betweenness(), &[1.0 / 6.0; 4]);
    }

    #[test]
    fn components_are_separated() {
        let g = graph(5, &[(0, 3), (1, 2)]);
        assert_eq!(g.components(), [vec![0, 3], vec![1, 2], vec![4]]);
    }
}
