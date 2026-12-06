use crate::geometry::normal;
use crate::{
    Bounds, Cluster, ClusterDag, ClusterId, Culling, Error, Hierarchy, NormalCone, Selection, View,
    MAX_CLUSTER_TRIANGLES, MAX_CLUSTER_VERTICES,
};
use aether_diag::codes::VG_PAGE;
use glam::Vec3;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Maximum serialized size, including page tables and alignment padding.
pub const PAGE_BYTES: usize = 64 * 1024;
const ALIGN: usize = 16;
pub(crate) const HEADER: usize = ALIGN;
pub(crate) const ENTRY: usize = ALIGN;
pub(crate) const CLUSTER_HEADER: usize = 3 * ALIGN;
const MAGIC: [u8; 4] = *b"AVGP";
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PageMetadata {
    pub size: u32,
    pub digest: [u8; 32],
    pub clusters: usize,
}

/// Always-resident hierarchy and address table, independent of the page payloads.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamLayout {
    pub(crate) hierarchy: Hierarchy,
    pub(crate) page_for_cluster: Vec<PageId>,
    pub(crate) pages: Vec<PageMetadata>,
    pub(crate) root_pages: Vec<PageId>,
}

impl ClusterDag {
    /// Consumes the unpaged build. Pages are emitted coarse-first in page ID order.
    pub fn into_pages(self, max_page_bytes: usize) -> Result<(StreamLayout, Vec<Vec<u8>>), Error> {
        if !(HEADER..=PAGE_BYTES).contains(&max_page_bytes) {
            return Err(page_error("page budget outside the supported range"));
        }
        let mut page_for_cluster = vec![PageId(0); self.meshes.len()];
        let mut pages = Vec::new();
        let mut metadata = Vec::new();
        let mut ids = Vec::new();
        let mut used = HEADER;
        let mut flush = |ids: &mut Vec<ClusterId>| {
            let id = PageId(pages.len() as u32);
            let bytes = encode_page(&self, id, ids);
            let clusters = ids.len();
            for id_in_page in ids.drain(..) {
                page_for_cluster[id_in_page.0 as usize] = id;
            }
            metadata.push(PageMetadata {
                size: bytes.len() as u32,
                digest: Sha256::digest(&bytes).into(),
                clusters,
            });
            pages.push(bytes);
        };
        let roots: BTreeSet<_> = self
            .hierarchy
            .roots
            .iter()
            .map(|root| root.0 as usize)
            .collect();
        let order = roots.iter().copied().chain(
            (0..self.hierarchy.groups.len())
                .rev()
                .filter(|i| !roots.contains(i)),
        );
        for index in order {
            let group = &self.hierarchy.groups[index];
            for id in group.cluster_ids() {
                let cluster = &self.hierarchy.clusters[id.0 as usize];
                let size = ENTRY
                    + cluster_size(cluster.vertex_count.into(), cluster.triangle_count.into());
                if HEADER + size > max_page_bytes {
                    return Err(page_error(format!("cluster {} exceeds page budget", id.0)));
                }
                if used + size > max_page_bytes {
                    flush(&mut ids);
                    used = HEADER;
                }
                ids.push(id);
                used += size;
            }
        }
        flush(&mut ids);
        let mut layout = StreamLayout {
            hierarchy: self.hierarchy,
            page_for_cluster,
            pages: metadata,
            root_pages: Vec::new(),
        };
        layout.index_roots();
        Ok((layout, pages))
    }
}

impl StreamLayout {
    pub fn hierarchy(&self) -> &Hierarchy {
        &self.hierarchy
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn root_pages(&self) -> &[PageId] {
        &self.root_pages
    }

    pub fn cluster_page(&self, id: ClusterId) -> Option<PageId> {
        self.page_for_cluster.get(id.0 as usize).copied()
    }

    pub fn page_size(&self, id: PageId) -> Option<usize> {
        self.pages.get(id.0 as usize).map(|page| page.size as usize)
    }

    pub(crate) fn index_roots(&mut self) {
        self.root_pages = self
            .hierarchy
            .roots
            .iter()
            .flat_map(|root| {
                self.hierarchy.groups[root.0 as usize]
                    .cluster_ids()
                    .map(|id| self.page_for_cluster[id.0 as usize])
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
    }

    /// Validates the payload against this layout before the caller publishes residency.
    pub fn open_page<'a>(&self, id: PageId, bytes: &'a [u8]) -> Result<PackedPage<'a>, Error> {
        let expected = self
            .pages
            .get(id.0 as usize)
            .ok_or_else(|| page_error("unknown page ID"))?;
        if bytes.len() != expected.size as usize || Sha256::digest(bytes)[..] != expected.digest {
            return Err(page_error("page size or content hash mismatch"));
        }
        let page = PackedPage::parse(bytes)?;
        if page.id != id
            || page.count != expected.clusters
            || page.clusters().any(|c| {
                self.cluster_page(c.id) != Some(id)
                    || self.hierarchy.cluster(c.id) != Some(&c.metadata())
            })
        {
            return Err(page_error("page contents disagree with the stream layout"));
        }
        Ok(page)
    }

    /// Supply one residency bit per page, from a single upload/eviction snapshot.
    pub fn select(
        &self,
        view: &View,
        culling: Culling<'_>,
        resident: &[bool],
    ) -> Result<Selection, Error> {
        if resident.len() != self.pages.len() {
            return Err(page_error("residency snapshot has the wrong page count"));
        }
        let is_resident = |id: PageId| resident[id.0 as usize];
        let missing: Vec<_> = self
            .root_pages
            .iter()
            .copied()
            .filter(|&id| !is_resident(id))
            .collect();
        if !missing.is_empty() {
            return Ok(Selection {
                clusters: Vec::new(),
                requests: missing,
                ready: false,
                stats: Default::default(),
            });
        }
        Ok(self
            .hierarchy
            .select_with(view, culling, |group, requests| {
                let mut complete = true;
                for id in group
                    .cluster_ids()
                    .map(|id| self.page_for_cluster[id.0 as usize])
                {
                    if !is_resident(id) {
                        requests.insert(id);
                        complete = false;
                    }
                }
                complete
            }))
    }
}

/// Portable page view. Bytes remain directly uploadable after validation.
#[derive(Clone, Copy, Debug)]
pub struct PackedPage<'a> {
    bytes: &'a [u8],
    id: PageId,
    count: usize,
}

impl<'a> PackedPage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if !(HEADER..=PAGE_BYTES).contains(&bytes.len())
            || bytes[..4] != MAGIC
            || u32_at(bytes, 4) != VERSION
        {
            return Err(page_error("invalid page header, size or format version"));
        }
        let id = PageId(u32_at(bytes, 8));
        let count = u32_at(bytes, 12) as usize;
        if count == 0 || count > (bytes.len() - HEADER) / ENTRY {
            return Err(page_error("page table is empty or truncated"));
        }
        let mut next = HEADER + count * ENTRY;
        let mut seen = BTreeSet::new();
        for i in 0..count {
            let entry = HEADER + i * ENTRY;
            let cluster_id = ClusterId(u32_at(bytes, entry));
            let start = u32_at(bytes, entry + 4) as usize;
            let size = u32_at(bytes, entry + 8) as usize;
            let end = start.checked_add(size).filter(|&end| end <= bytes.len());
            if start != next || u32_at(bytes, entry + 12) != 0 || !seen.insert(cluster_id) {
                return Err(page_error(
                    "invalid page offset, reserved word or duplicate cluster ID",
                ));
            }
            let end = end.ok_or_else(|| page_error("cluster payload is truncated"))?;
            ClusterView {
                id: cluster_id,
                bytes: &bytes[start..end],
            }
            .validate()?;
            next = end;
        }
        if next != bytes.len() {
            return Err(page_error("unexpected trailing page bytes"));
        }
        Ok(Self { bytes, id, count })
    }

    pub fn id(self) -> PageId {
        self.id
    }

    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub fn clusters(self) -> impl ExactSizeIterator<Item = ClusterView<'a>> {
        (0..self.count).map(move |i| {
            let entry = HEADER + i * ENTRY;
            let start = u32_at(self.bytes, entry + 4) as usize;
            let end = start + u32_at(self.bytes, entry + 8) as usize;
            ClusterView {
                id: ClusterId(u32_at(self.bytes, entry)),
                bytes: &self.bytes[start..end],
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackedVertex {
    pub position: Vec3,
    pub source_id: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct ClusterView<'a> {
    pub id: ClusterId,
    bytes: &'a [u8],
}

impl ClusterView<'_> {
    pub fn metadata(self) -> Cluster {
        read_cluster_header(self.bytes)
    }

    pub fn vertex(self, index: u8) -> Option<PackedVertex> {
        (index < self.bytes[28]).then(|| self.read_vertex(usize::from(index)))
    }

    pub fn triangle(self, index: u8) -> Option<[u8; 3]> {
        (index < self.bytes[29]).then(|| {
            self.read_triangle_word(usize::from(index))[..3]
                .try_into()
                .expect("three bytes")
        })
    }

    fn read_vertex(self, index: usize) -> PackedVertex {
        let offset = CLUSTER_HEADER + index * ALIGN;
        PackedVertex {
            position: vec_at(self.bytes, offset),
            source_id: u32_at(self.bytes, offset + 12),
        }
    }

    fn read_triangle_word(self, index: usize) -> [u8; 4] {
        let offset = CLUSTER_HEADER + usize::from(self.bytes[28]) * ALIGN + index * 4;
        self.bytes[offset..offset + 4]
            .try_into()
            .expect("triangle word")
    }

    fn validate(self) -> Result<(), Error> {
        let invalid = || page_error(format!("invalid cluster payload for ID {}", self.id.0));
        if self.bytes.len() < CLUSTER_HEADER {
            return Err(invalid());
        }
        let meta = self.metadata();
        let nv = usize::from(meta.vertex_count);
        let nt = usize::from(meta.triangle_count);
        if !valid_cluster_header(self.bytes, &meta) || self.bytes.len() != cluster_size(nv, nt) {
            return Err(invalid());
        }
        let mut positions = [Vec3::ZERO; MAX_CLUSTER_VERTICES];
        let mut sources = BTreeSet::new();
        for (i, target) in positions[..nv].iter_mut().enumerate() {
            let vertex = self.read_vertex(i);
            if !vertex.position.is_finite() || !sources.insert(vertex.source_id) {
                return Err(invalid());
            }
            *target = vertex.position;
        }
        if meta.bounds != Bounds::from_points(positions[..nv].iter().copied()) {
            return Err(invalid());
        }
        let cone = meta
            .cone
            .map(|cone| (cone.axis.as_dvec3().normalize(), f64::from(cone.min_cos)));
        let mut triangles = BTreeSet::new();
        let mut used = 0u64;
        for i in 0..nt {
            let [a, b, c, reserved] = self.read_triangle_word(i);
            let mut indices = [a, b, c];
            if reserved != 0 || indices.iter().any(|&v| usize::from(v) >= nv) {
                return Err(invalid());
            }
            let [a, b, c] = indices.map(|v| {
                used |= 1 << v;
                positions[usize::from(v)]
            });
            indices.sort_unstable();
            let face = normal(a, b, c);
            if face.length_squared() == 0.0
                || !triangles.insert(indices)
                || cone.is_some_and(|(axis, min_cos)| face.normalize().dot(axis) < min_cos)
            {
                return Err(invalid());
            }
        }
        let padding = CLUSTER_HEADER + nv * ALIGN + nt * 4;
        if used.count_ones() as usize != nv || self.bytes[padding..].iter().any(|&byte| byte != 0) {
            return Err(invalid());
        }
        Ok(())
    }
}

pub(crate) fn cluster_size(vertices: usize, triangles: usize) -> usize {
    (CLUSTER_HEADER + vertices * ALIGN + triangles * 4).next_multiple_of(ALIGN)
}

fn encode_page(dag: &ClusterDag, id: PageId, ids: &[ClusterId]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER + ids.len() * ENTRY];
    bytes[..4].copy_from_slice(&MAGIC);
    for (index, value) in [VERSION, id.0, ids.len() as u32].into_iter().enumerate() {
        bytes[4 + index * 4..8 + index * 4].copy_from_slice(&value.to_le_bytes());
    }
    for (i, &id) in ids.iter().enumerate() {
        let cluster = &dag.hierarchy.clusters[id.0 as usize];
        let mesh = &dag.meshes[id.0 as usize];
        let start = bytes.len();
        let size = cluster_size(mesh.vertex_ids.len(), mesh.triangles.len());
        let entry = HEADER + i * ENTRY;
        for (index, value) in [id.0, start as u32, size as u32].into_iter().enumerate() {
            bytes[entry + index * 4..entry + index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        write_cluster_header(&mut bytes, cluster);
        for &id in &mesh.vertex_ids {
            append_vec(&mut bytes, dag.positions[id as usize]);
            bytes.extend(id.to_le_bytes());
        }
        for &[a, b, c] in &mesh.triangles {
            bytes.extend([a, b, c, 0]);
        }
        bytes.resize(start + size, 0);
    }
    bytes
}

pub(crate) fn write_cluster_header(bytes: &mut Vec<u8>, cluster: &Cluster) {
    append_vec(bytes, cluster.bounds.min);
    bytes.extend(cluster.material.to_le_bytes());
    append_vec(bytes, cluster.bounds.max);
    bytes.extend([cluster.vertex_count, cluster.triangle_count, 0, 0]);
    if let Some(cone) = cluster.cone {
        append_vec(bytes, cone.axis);
        bytes.extend(cone.min_cos.to_le_bytes());
    } else {
        bytes.extend([0; ALIGN]);
    }
}

pub(crate) fn read_cluster_header(bytes: &[u8]) -> Cluster {
    let min_cos = f32_at(bytes, 44);
    Cluster {
        bounds: Bounds {
            min: vec_at(bytes, 0),
            max: vec_at(bytes, 16),
        },
        material: u32_at(bytes, 12),
        vertex_count: bytes[28],
        triangle_count: bytes[29],
        cone: (min_cos != 0.0).then(|| NormalCone {
            axis: vec_at(bytes, 32),
            min_cos,
        }),
    }
}

pub(crate) fn valid_cluster_header(bytes: &[u8], data: &Cluster) -> bool {
    (3..=MAX_CLUSTER_VERTICES).contains(&usize::from(data.vertex_count))
        && (1..=MAX_CLUSTER_TRIANGLES).contains(&usize::from(data.triangle_count))
        && data.bounds.valid()
        && bytes[30..32] == [0; 2]
        && match data.cone {
            Some(cone) => {
                cone.axis.is_finite()
                    && (cone.axis.length_squared() - 1.0).abs() <= 1e-5
                    && 0.0 < cone.min_cos
                    && cone.min_cos <= 1.0
            }
            None => bytes[32..48] == [0; 16],
        }
}

pub(crate) fn append_vec(bytes: &mut Vec<u8>, point: Vec3) {
    for coordinate in point.to_array() {
        bytes.extend(coordinate.to_le_bytes());
    }
}

pub(crate) fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("validated word address"),
    )
}

fn f32_at(bytes: &[u8], offset: usize) -> f32 {
    f32::from_bits(u32_at(bytes, offset))
}

pub(crate) fn vec_at(bytes: &[u8], offset: usize) -> Vec3 {
    Vec3::new(
        f32_at(bytes, offset),
        f32_at(bytes, offset + 4),
        f32_at(bytes, offset + 8),
    )
}

pub(crate) fn page_error(detail: impl Into<String>) -> Error {
    Error::new(VG_PAGE, detail)
}
