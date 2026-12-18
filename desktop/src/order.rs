// Port of PaddleX layout_analysis/utils.py, Apache-2.0, © 2024 PaddlePaddle Authors.
fn cycle(
    edges: &[Vec<f32>],
    stack: &mut Vec<usize>,
    seen: &mut [bool],
    i: usize,
) -> Option<Vec<usize>> {
    if let Some(start) = stack.iter().position(|&v| v == i) {
        return Some(stack[start..].to_vec());
    }
    if seen[i] {
        return None;
    }
    seen[i] = true;
    stack.push(i);
    for (j, &value) in edges[i].iter().enumerate() {
        if value > 0.
            && let Some(c) = cycle(edges, stack, seen, j)
        {
            return Some(c);
        }
    }
    stack.pop();
    None
}

pub fn decode(ids: &[usize], rel: &[f32], next: &[f32], dim: usize) -> Vec<usize> {
    let n = ids.len();
    let mut edges = vec![vec![0.; n]; n];
    let mut votes = edges.clone();
    for (i, &x) in ids.iter().enumerate() {
        for (j, &y) in ids.iter().enumerate() {
            if x != y {
                edges[i][j] = next[x * dim + y].max(0.);
                votes[i][j] = 1. / (1. + (-rel[x * dim + y]).exp());
            }
        }
    }
    loop {
        let mut seen = vec![false; n];
        let Some(c) = (0..n).find_map(|i| cycle(&edges, &mut vec![], &mut seen, i)) else {
            break;
        };
        let (a, b) = c
            .iter()
            .copied()
            .zip(c.iter().copied().cycle().skip(1))
            .min_by(|&(a, b), &(x, y)| edges[a][b].total_cmp(&edges[x][y]))
            .unwrap();
        edges[a][b] = 0.;
    }
    let mut groups = vec![];
    let mut used = vec![false; n];
    for start in 0..n {
        if used[start] {
            continue;
        }
        let mut nodes = vec![start];
        used[start] = true;
        let mut i = 0;
        while i < nodes.len() {
            let a = nodes[i];
            for j in 0..n {
                if !used[j] && (edges[a][j] > 0. || edges[j][a] > 0.) {
                    nodes.push(j);
                    used[j] = true
                }
            }
            i += 1
        }
        let mean = nodes
            .iter()
            .map(|&j| votes.iter().map(|r| r[j]).sum::<f32>())
            .sum::<f32>()
            / nodes.len() as f32;
        let mut seq = vec![];
        while !nodes.is_empty() {
            let candidates: Vec<_> = nodes
                .iter()
                .copied()
                .filter(|&j| nodes.iter().all(|&k| edges[k][j] == 0.))
                .collect();
            let score = |a: usize| candidates.iter().map(|&j| votes[a][j]).sum::<f32>();
            let pick = *candidates
                .iter()
                .max_by(|&&a, &&b| score(a).total_cmp(&score(b)).then(b.cmp(&a)))
                .unwrap();
            seq.push(ids[pick]);
            nodes.retain(|&i| i != pick)
        }
        groups.push((mean, seq));
    }
    groups.sort_by(|a, b| a.0.total_cmp(&b.0));
    groups.into_iter().flat_map(|(_, g)| g).collect()
}
#[test]
fn weakest_edge_breaks_cycle() {
    assert_eq!(
        decode(
            &[0, 1, 2],
            &[0.; 9],
            &[0., 3., 0., 0., 0., 2., 1., 0., 0.],
            3
        ),
        [0, 1, 2]
    );
}
