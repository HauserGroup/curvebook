//! Hierarchical and consensus clustering `ResultTab` builders.

use curvebook_doc::{ChecklistStatus, ClusterDistance, ClusterLinkage, ResultCell, ResultSheet, ResultTabKind};
use curvebook_math::sum::SummaryMoments;

use super::super::clustering::{
    MAX_CLUSTER_MATRIX_TAB_N, compute_mean_silhouette_from_dist, cophenetic_correlation, cophenetic_distance_matrix, cut_dendrogram,
    cut_dendrogram_at_height, hierarchical_clustering_from_dist, pairwise_distance_matrix,
};
use super::super::kmeans_consensus::ConsensusOptimalKResult;
use curvebook_stats_core::common::{build_tab, checklist_item, count_cell, int_cell, num_cell, opt_num_cell, push_scalar};
use curvebook_stats_core::error::StatsError;

pub(super) fn append_consensus_clustering_tabs(out: &mut ResultSheet, cons: &ConsensusOptimalKResult) {
    let m_headers = vec![
        String::from("Clusters (k)"),
        String::from("Ball-Hall"),
        String::from("Calinski-Harabasz"),
        String::from("C-Index"),
        String::from("Davies-Bouldin"),
        String::from("Dunn"),
        String::from("Frey"),
        String::from("Friedman"),
        String::from("Hartigan"),
        String::from("Krzanowski-Lai"),
        String::from("Marriot"),
        String::from("McClain"),
        String::from("Ptbiserial"),
        String::from("Ratkowsky"),
        String::from("Rubin"),
        String::from("Silhouette"),
        String::from("TraceW"),
    ];
    let m_labels: Vec<String> = cons.metrics_by_k.iter().map(|m| format!("k = {}", m.k)).collect();
    let m_rows: Vec<Vec<ResultCell>> = cons
        .metrics_by_k
        .iter()
        .map(|m| {
            vec![
                count_cell(m.k),
                opt_num_cell(m.ball_hall),
                opt_num_cell(m.calinski_harabasz),
                opt_num_cell(m.c_index),
                opt_num_cell(m.davies_bouldin),
                opt_num_cell(m.dunn),
                opt_num_cell(m.frey),
                opt_num_cell(m.friedman),
                opt_num_cell(m.hartigan),
                opt_num_cell(m.krzanowski_lai),
                opt_num_cell(m.marriot),
                opt_num_cell(m.mcclain),
                opt_num_cell(m.ptbiserial),
                opt_num_cell(m.ratkowsky),
                opt_num_cell(m.rubin),
                opt_num_cell(m.silhouette),
                opt_num_cell(m.trace_w),
            ]
        })
        .collect();
    out.tabs.push(build_tab("cluster-metrics", "Cluster metrics", ResultTabKind::ModelComparison, m_headers, m_labels, m_rows));

    let v_labels: Vec<String> = cons.index_votes.iter().map(|v| v.index_name.clone()).collect();
    let v_rows: Vec<Vec<ResultCell>> = cons
        .index_votes
        .iter()
        .map(|v| {
            vec![v.voted_k.map_or(ResultCell::Empty, count_cell), ResultCell::Text(v.skip_reason.clone().unwrap_or_else(|| String::from("Voted")))]
        })
        .collect();
    out.tabs.push(build_tab(
        "consensus-k-votes",
        "Consensus optimal-k index votes (17 indices)",
        ResultTabKind::Diagnostics,
        vec![String::from("Voted k"), String::from("Status")],
        v_labels,
        v_rows,
    ));

    let g_labels: Vec<String> = cons.gap_curve.iter().map(|g| format!("k = {}", g.k)).collect();
    let g_rows: Vec<Vec<ResultCell>> = cons
        .gap_curve
        .iter()
        .map(|g| vec![count_cell(g.k), num_cell(g.log_w), num_cell(g.expected_log_w), num_cell(g.gap), num_cell(g.se_sim)])
        .collect();
    out.tabs.push(build_tab(
        "gap-statistic",
        "Gap statistic coordinates (Tibshirani et al. 2001)",
        ResultTabKind::CurveCoordinates,
        vec![String::from("Clusters (k)"), String::from("log(W)"), String::from("E[log(W*)]"), String::from("Gap(k)"), String::from("SE(sim)")],
        g_labels,
        g_rows,
    ));
}

#[derive(Clone, Copy)]
pub(super) struct HierarchicalTabMeta<'a> {
    pub(super) dist_label: &'a str,
    pub(super) link_label: &'a str,
    pub(super) cut_height: Option<f64>,
    pub(super) both_directions: bool,
}

pub(super) fn append_column_hierarchical_tabs(
    out: &mut ResultSheet,
    rows: &[Vec<f64>],
    var_labels: &[String],
    dist_metric: ClusterDistance,
    link_rule: ClusterLinkage,
    meta: HierarchicalTabMeta<'_>,
) -> Result<Option<f64>, StatsError> {
    let HierarchicalTabMeta { dist_label, link_label, cut_height, both_directions } = meta;
    let p = var_labels.len();
    if p < 2 {
        return Ok(None);
    }
    let mut col_vecs: Vec<Vec<f64>> = (0..p).map(|j| rows.iter().map(|r| r[j]).collect()).collect();
    for col in &mut col_vecs {
        if let Ok(m) = SummaryMoments::from_slice(col) {
            if let Ok(sd) = m.sample_sd()
                && sd.is_finite()
                && sd > 0.0
            {
                for v in col.iter_mut() {
                    *v = (*v - m.mean) / sd;
                }
            } else {
                // Center constant columns to 0.0 so Euclidean/Manhattan distances reflect zero
                // standardized variance rather than unstandardized raw scale offsets.
                for v in col.iter_mut() {
                    *v = 0.0;
                }
            }
        }
    }
    let col_dist = pairwise_distance_matrix(&col_vecs, dist_metric)?;
    let col_merges = hierarchical_clustering_from_dist(&col_dist, link_rule)?;
    let col_coph = cophenetic_distance_matrix(p, &col_merges)?;
    let r_col = cophenetic_correlation(&col_dist, &col_coph);
    if let Some(rc) = r_col {
        push_scalar(out, "cophenetic_r_columns", None, rc);
    }
    let cd_headers = vec![String::from("Left"), String::from("Right"), format!("{link_label} distance"), String::from("Cluster size")];
    let cd_labels: Vec<String> = (1..=col_merges.len()).map(|s| format!("Merge {s}")).collect();
    let cd_rows: Vec<Vec<ResultCell>> =
        col_merges.iter().map(|m| vec![dendro_id_cell(m.left), dendro_id_cell(m.right), num_cell(m.distance), count_cell(m.cluster_size)]).collect();
    let mut col_dendro_tab = build_tab(
        "hierarchical-dendrogram-columns",
        format!("{link_label} column dendrogram linkage ({dist_label})"),
        ResultTabKind::ModelComparison,
        cd_headers,
        cd_labels,
        cd_rows,
    );
    col_dendro_tab.footnotes.push(format!(
        "Column clustering z-standardizes each variable (mean 0, sample SD 1; constant variables centered to 0) before computing {dist_label} distances; row clustering uses raw variable scales."
    ));
    out.tabs.push(col_dendro_tab);
    if let Some(h) = cut_height {
        let cut_assigns = cut_dendrogram_at_height(p, &col_merges, h)?;
        let k_cut = cut_assigns.iter().copied().max().map_or(0, |m| m + 1);
        push_scalar(out, "Cut-height clusters (columns)", None, k_cut as f64);
        let cut_rows: Vec<Vec<ResultCell>> = cut_assigns.iter().map(|&c| vec![count_cell(c + 1)]).collect();
        let mut col_cut_tab = build_tab(
            "hierarchical-height-cut-columns",
            format!("Hierarchical column clusters at height <= {h:.4}"),
            ResultTabKind::ParametersAndConfidenceIntervals,
            vec![String::from("Assigned cluster")],
            var_labels.to_vec(),
            cut_rows,
        );
        if both_directions {
            col_cut_tab.footnotes.push(format!(
                "Shared cut height {h:.4} is applied to z-standardized column distances here and to raw-scale row distances in the row cut table."
            ));
        }
        out.tabs.push(col_cut_tab);
    }
    Ok(r_col)
}

fn dendro_id_cell(id: isize) -> ResultCell {
    match i64::try_from(id) {
        Ok(n) => int_cell(n),
        Err(_) => num_cell(id as f64),
    }
}

pub(super) fn append_row_hierarchical_tabs(
    out: &mut ResultSheet,
    n: usize,
    merges: &[super::super::types::DendrogramMerge],
    coph_mat: &[Vec<f64>],
    dist_mat: &[Vec<f64>],
    obs_labels: &[String],
    meta: HierarchicalTabMeta<'_>,
) -> Result<(), StatsError> {
    let HierarchicalTabMeta { dist_label, link_label, cut_height, both_directions } = meta;
    let d_headers = vec![String::from("Left"), String::from("Right"), format!("{link_label} distance"), String::from("Cluster size")];
    let d_labels: Vec<String> = (1..=merges.len()).map(|s| format!("Merge {s}")).collect();
    let d_rows: Vec<Vec<ResultCell>> =
        merges.iter().map(|m| vec![dendro_id_cell(m.left), dendro_id_cell(m.right), num_cell(m.distance), count_cell(m.cluster_size)]).collect();
    out.tabs.push(build_tab(
        "hierarchical-dendrogram",
        format!("{link_label} dendrogram linkage ({dist_label})"),
        ResultTabKind::ModelComparison,
        d_headers,
        d_labels,
        d_rows,
    ));

    if let Some(h) = cut_height {
        let cut_assigns = cut_dendrogram_at_height(n, merges, h)?;
        let k_cut = cut_assigns.iter().copied().max().map_or(0, |m| m + 1);
        push_scalar(out, "Cut-height clusters (rows)", None, k_cut as f64);
        let cut_rows: Vec<Vec<ResultCell>> = cut_assigns.iter().map(|&c| vec![count_cell(c + 1)]).collect();
        let mut row_cut_tab = build_tab(
            "hierarchical-height-cut",
            format!("Hierarchical row clusters at height <= {h:.4}"),
            ResultTabKind::ParametersAndConfidenceIntervals,
            vec![String::from("Assigned cluster")],
            obs_labels.to_vec(),
            cut_rows,
        );
        if both_directions {
            row_cut_tab.footnotes.push(format!(
                "Shared cut height {h:.4} is applied to raw-scale row distances here and to z-standardized column distances in the column cut table."
            ));
        }
        out.tabs.push(row_cut_tab);
    }

    let max_hier_k = n.saturating_sub(1).min(8);
    if max_hier_k >= 2 {
        let mut h_labels = Vec::with_capacity(max_hier_k - 1);
        let mut h_rows = Vec::with_capacity(max_hier_k - 1);
        for k_cut in 2..=max_hier_k {
            let assigns = cut_dendrogram(n, merges, k_cut)?;
            let sil = compute_mean_silhouette_from_dist(dist_mat, &assigns, k_cut);
            let mut counts = vec![0_usize; k_cut];
            for &c in &assigns {
                counts[c] += 1;
            }
            let min_sz = counts.iter().copied().min().unwrap_or(0);
            let max_sz = counts.iter().copied().max().unwrap_or(0);
            let cut_h = merges.get(n - k_cut).map_or(0.0, |m| m.distance);
            h_labels.push(format!("k = {k_cut}"));
            h_rows.push(vec![count_cell(k_cut), num_cell(cut_h), num_cell(sil), count_cell(min_sz), count_cell(max_sz)]);
        }
        out.tabs.push(build_tab(
            "hierarchical-cut-silhouettes",
            format!("Hierarchical cut silhouette widths ({link_label}, {dist_label})"),
            ResultTabKind::Diagnostics,
            vec![
                String::from("Clusters (k)"),
                String::from("Cut height"),
                String::from("Mean silhouette"),
                String::from("Min cluster size"),
                String::from("Max cluster size"),
            ],
            h_labels,
            h_rows,
        ));
    }

    if n <= MAX_CLUSTER_MATRIX_TAB_N {
        let dist_rows: Vec<Vec<ResultCell>> = dist_mat.iter().map(|r| r.iter().map(|&v| num_cell(v)).collect()).collect();
        out.tabs.push(build_tab(
            "clustering-distance-matrix",
            format!("Pairwise dissimilarity matrix ({dist_label})"),
            ResultTabKind::CovarianceMatrix,
            obs_labels.to_vec(),
            obs_labels.to_vec(),
            dist_rows,
        ));

        let coph_rows: Vec<Vec<ResultCell>> = coph_mat.iter().map(|r| r.iter().map(|&v| num_cell(v)).collect()).collect();
        out.tabs.push(build_tab(
            "cophenetic-distance-matrix",
            format!("Cophenetic distance matrix ({link_label})"),
            ResultTabKind::CovarianceMatrix,
            obs_labels.to_vec(),
            obs_labels.to_vec(),
            coph_rows,
        ));
    } else {
        out.checklist.push(checklist_item(
            "Dense pairwise & cophenetic matrices omitted for large n",
            ChecklistStatus::Info,
            Some(format!("n = {n} exceeds dense table cap ({MAX_CLUSTER_MATRIX_TAB_N})")),
            "Cophenetic correlation (r), dendrogram linkage schedule, and cluster assignments are still reported.",
        ));
    }
    Ok(())
}

pub(super) const fn cluster_distance_label(distance: ClusterDistance) -> &'static str {
    match distance {
        ClusterDistance::Euclidean => "Euclidean",
        ClusterDistance::Manhattan => "Manhattan",
        ClusterDistance::Pearson => "Pearson (1 - r)",
        ClusterDistance::Cosine => "Cosine (1 - cos)",
    }
}

#[inline]
pub(super) const fn cluster_linkage_label(linkage: ClusterLinkage) -> &'static str {
    match linkage {
        ClusterLinkage::Ward => "Ward.D2",
        ClusterLinkage::Complete => "Complete",
        ClusterLinkage::Single => "Single",
        ClusterLinkage::Upgma => "UPGMA",
        ClusterLinkage::Wpgma => "WPGMA",
        ClusterLinkage::Centroid => "Centroid",
        ClusterLinkage::Median => "Median",
    }
}
