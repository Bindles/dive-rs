//! JSON export (`runtime/export`).

use crate::analyze::AnalysisResult;
use crate::archive::Image;
use crate::tree::FileInfo;
use serde::Serialize;

#[derive(Serialize)]
pub struct ExportLayer {
    pub index: usize,
    pub id: String,
    #[serde(rename = "digestId")]
    pub digest_id: String,
    #[serde(rename = "sizeBytes")]
    pub size_bytes: u64,
    pub command: String,
    #[serde(rename = "fileList")]
    pub file_list: Vec<FileInfo>,
}

#[derive(Serialize)]
pub struct FileReference {
    pub count: usize,
    #[serde(rename = "sizeBytes")]
    pub size_bytes: u64,
    pub file: String,
}

#[derive(Serialize)]
pub struct ExportImage {
    #[serde(rename = "sizeBytes")]
    pub size_bytes: u64,
    #[serde(rename = "inefficientBytes")]
    pub inefficient_bytes: u64,
    #[serde(rename = "efficiencyScore")]
    pub efficiency_score: f64,
    #[serde(rename = "fileReference")]
    pub file_reference: Vec<FileReference>,
}

#[derive(Serialize)]
pub struct Export {
    pub layer: Vec<ExportLayer>,
    pub image: ExportImage,
}

pub fn build(image: &Image, analysis: &AnalysisResult) -> Export {
    let mut layers = Vec::with_capacity(image.layers.len());
    for l in &image.layers {
        let file_list: Vec<FileInfo> = l
            .tree
            .order_child_first()
            .into_iter()
            .map(|n| l.tree.nodes[n].info.clone())
            .collect();
        layers.push(ExportLayer {
            index: l.index,
            id: l.id.clone(),
            digest_id: l.digest.clone(),
            size_bytes: l.size,
            command: l.command.clone(),
            file_list,
        });
    }
    let n = analysis.inefficiencies.len();
    let mut file_reference = Vec::with_capacity(n);
    for idx in 0..n {
        let f = &analysis.inefficiencies[n - 1 - idx];
        file_reference.push(FileReference {
            count: f.count,
            size_bytes: f.cumulative_size.max(0) as u64,
            file: f.path.clone(),
        });
    }
    Export {
        layer: layers,
        image: ExportImage {
            size_bytes: analysis.size_bytes,
            inefficient_bytes: analysis.wasted_bytes,
            efficiency_score: analysis.efficiency,
            file_reference,
        },
    }
}
