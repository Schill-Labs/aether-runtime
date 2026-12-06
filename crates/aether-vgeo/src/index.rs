use crate::stream::{
    append_vec, cluster_size, page_error, read_cluster_header, u32_at, valid_cluster_header,
    vec_at, write_cluster_header, PageMetadata, CLUSTER_HEADER, ENTRY, HEADER,
};
use crate::{Bounds, Error, Group, GroupId, Hierarchy, PageId, StreamLayout, PAGE_BYTES};

const MAGIC: [u8; 4] = *b"AVGI";
const VERSION: u32 = 1;
const INDEX_HEADER: usize = 32;
const CLUSTER_RECORD: usize = CLUSTER_HEADER + 4;
const GROUP_RECORD: usize = 48;
const PAGE_RECORD: usize = 36;

impl StreamLayout {
    /// Persistent metadata for independent streaming after the cooker exits.
    pub fn encode_index(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(MAGIC);
        let groups = &self.hierarchy.groups;
        let roots = &self.hierarchy.roots;
        for word in [
            VERSION,
            self.hierarchy.clusters.len() as u32,
            groups.len() as u32,
            roots.len() as u32,
            self.pages.len() as u32,
            (groups.len() - roots.len()) as u32,
            0,
        ] {
            bytes.extend(word.to_le_bytes());
        }
        for (data, page) in self.hierarchy.clusters.iter().zip(&self.page_for_cluster) {
            write_cluster_header(&mut bytes, data);
            bytes.extend(page.0.to_le_bytes());
        }
        let mut child_start = 0;
        for group in groups {
            for word in [
                group.clusters.start,
                group.clusters.len() as u32,
                child_start,
                group.children.len() as u32,
            ] {
                bytes.extend(word.to_le_bytes());
            }
            append_vec(&mut bytes, group.bounds.min);
            append_vec(&mut bytes, group.bounds.max);
            bytes.extend(group.error.to_le_bytes());
            child_start += group.children.len() as u32;
        }
        for id in roots
            .iter()
            .chain(groups.iter().flat_map(|group| &group.children))
        {
            bytes.extend(id.0.to_le_bytes());
        }
        for page in &self.pages {
            bytes.extend(page.size.to_le_bytes());
            bytes.extend(page.digest);
        }
        bytes
    }

    /// Restores metadata without eagerly loading any geometry pages.
    pub fn decode_index(bytes: &[u8]) -> Result<Self, Error> {
        let invalid = || page_error("invalid virtual geometry stream index");
        if bytes.len() < INDEX_HEADER
            || bytes[..4] != MAGIC
            || u32_at(bytes, 4) != VERSION
            || u32_at(bytes, 28) != 0
        {
            return Err(invalid());
        }
        let [clusters, groups, roots, pages, children] =
            [8, 12, 16, 20, 24].map(|offset| u32_at(bytes, offset) as usize);
        if roots == 0
            || roots.checked_add(children) != Some(groups)
            || groups > clusters
            || pages == 0
            || pages > clusters
        {
            return Err(invalid());
        }
        let spans = [
            (clusters, CLUSTER_RECORD),
            (groups, GROUP_RECORD),
            (roots, 4),
            (children, 4),
            (pages, PAGE_RECORD),
        ];
        let total = spans
            .iter()
            .try_fold(INDEX_HEADER, |total, &(count, stride)| {
                total.checked_add(count.checked_mul(stride)?)
            });
        if total != Some(bytes.len()) {
            return Err(invalid());
        }
        let mut offset = INDEX_HEADER;
        let [cluster_bytes, group_bytes, root_bytes, child_bytes, page_bytes] =
            spans.map(|(count, stride)| {
                let start = offset;
                offset += count * stride;
                &bytes[start..offset]
            });
        let mut layout = Self {
            hierarchy: Hierarchy {
                clusters: Vec::with_capacity(clusters),
                groups: Vec::with_capacity(groups),
                roots: Vec::with_capacity(roots),
                root_nodes: Vec::new(),
            },
            page_for_cluster: Vec::with_capacity(clusters),
            pages: page_bytes
                .as_chunks::<PAGE_RECORD>()
                .0
                .iter()
                .map(|record| PageMetadata {
                    size: u32_at(record, 0),
                    digest: record[4..].try_into().expect("SHA-256 digest"),
                    clusters: 0,
                })
                .collect(),
            root_pages: Vec::new(),
        };

        let mut packed_sizes = vec![HEADER; pages];
        for record in cluster_bytes.as_chunks::<CLUSTER_RECORD>().0 {
            let cluster = read_cluster_header(record);
            let page = PageId(u32_at(record, CLUSTER_HEADER));
            if !valid_cluster_header(record, &cluster) || page.0 as usize >= pages {
                return Err(invalid());
            }
            let size = &mut packed_sizes[page.0 as usize];
            *size +=
                ENTRY + cluster_size(cluster.vertex_count.into(), cluster.triangle_count.into());
            if *size > PAGE_BYTES {
                return Err(invalid());
            }
            layout.pages[page.0 as usize].clusters += 1;
            layout.hierarchy.clusters.push(cluster);
            layout.page_for_cluster.push(page);
        }
        if layout
            .pages
            .iter()
            .zip(packed_sizes)
            .any(|(page, size)| page.clusters == 0 || page.size as usize != size)
        {
            return Err(invalid());
        }

        let mut covered = vec![false; groups];
        let mut next_cluster = 0;
        let mut next_child = 0;
        for (index, record) in group_bytes.as_chunks::<GROUP_RECORD>().0.iter().enumerate() {
            let [start, count, child_start, child_count] =
                [0, 4, 8, 12].map(|offset| u32_at(record, offset) as usize);
            let end = start
                .checked_add(count)
                .filter(|&end| end <= clusters)
                .ok_or_else(invalid)?;
            let child_end = child_start
                .checked_add(child_count)
                .filter(|&end| end <= children)
                .ok_or_else(invalid)?;
            let bounds = Bounds {
                min: vec_at(record, 16),
                max: vec_at(record, 28),
            };
            let error = f64::from_le_bytes(record[40..].try_into().expect("f64 error"));
            if start != next_cluster
                || child_start != next_child
                || !(1..=8).contains(&count)
                || child_count > 8
                || !bounds.valid()
                || !error.is_finite()
                || error < 0.0
                || (child_count == 0 && (count != 1 || error != 0.0))
            {
                return Err(invalid());
            }
            let triangle_count = |range: std::ops::Range<usize>| {
                layout.hierarchy.clusters[range]
                    .iter()
                    .map(|cluster| usize::from(cluster.triangle_count))
                    .sum::<usize>()
            };
            if layout.hierarchy.clusters[start..end]
                .iter()
                .any(|cluster| !bounds.contains(cluster.bounds))
            {
                return Err(invalid());
            }
            let mut finer = Vec::with_capacity(child_count);
            let mut finer_triangles = 0;
            let mut finer_clusters = 0;
            for child in child_bytes[child_start * 4..child_end * 4]
                .as_chunks::<4>()
                .0
            {
                let id = GroupId(u32::from_le_bytes(*child));
                let child = id.0 as usize;
                if child >= index || std::mem::replace(&mut covered[child], true) {
                    return Err(invalid());
                }
                let child = &layout.hierarchy.groups[child];
                if !bounds.contains(child.bounds) || error < child.error {
                    return Err(invalid());
                }
                finer_clusters += child.clusters.len();
                finer_triangles +=
                    triangle_count(child.clusters.start as usize..child.clusters.end as usize);
                finer.push(id);
            }
            if child_count > 0
                && (count > finer_clusters || triangle_count(start..end) >= finer_triangles)
            {
                return Err(invalid());
            }
            layout.hierarchy.groups.push(Group {
                clusters: start as u32..end as u32,
                children: finer,
                bounds,
                error,
            });
            next_cluster = end;
            next_child = child_end;
        }
        if next_cluster != clusters || next_child != children {
            return Err(invalid());
        }
        for bytes in root_bytes.as_chunks::<4>().0 {
            let id = GroupId(u32::from_le_bytes(*bytes));
            if id.0 as usize >= groups || std::mem::replace(&mut covered[id.0 as usize], true) {
                return Err(invalid());
            }
            layout.hierarchy.roots.push(id);
        }
        layout.hierarchy.index_roots();
        layout.index_roots();
        Ok(layout)
    }
}
