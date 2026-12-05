//! Dynamic AABB tree (incrementally balanced, SAH-guided insertion) with fat proxies.
//!
//! A proxy is reinserted only when its body's tight AABB leaves the stored fat AABB, so
//! resting and sleeping bodies cost nothing. Reinserted proxies go into a move buffer;
//! only those query the tree for new pairs, and the pair cache keeps existing pairs alive
//! until their fat boxes separate.

use super::body::NONE;
use super::math::Aabb;

#[derive(Clone, Copy, Debug)]
struct Node {
    aabb: Aabb,
    parent: u32,
    child1: u32,
    child2: u32,
    height: i32,
    /// Body slot for leaves.
    body: u32,
}

impl Node {
    #[inline]
    fn is_leaf(&self) -> bool {
        self.child1 == NONE
    }
}

pub struct DynamicTree {
    nodes: Vec<Node>,
    root: u32,
    free: u32,
    stack: Vec<u32>,
}

impl DynamicTree {
    pub fn with_capacity(capacity: usize) -> Self {
        let mut t = Self { nodes: Vec::with_capacity(capacity * 2), root: NONE, free: NONE, stack: Vec::with_capacity(256) };
        t.grow(capacity.max(16) * 2);
        t
    }

    fn grow(&mut self, n: usize) {
        let start = self.nodes.len();
        for k in start..start + n {
            self.nodes.push(Node {
                aabb: Aabb::EMPTY,
                parent: if k + 1 < start + n { (k + 1) as u32 } else { self.free },
                child1: NONE,
                child2: NONE,
                height: -1,
                body: NONE,
            });
        }
        self.free = start as u32;
    }

    fn alloc_node(&mut self) -> u32 {
        if self.free == NONE {
            let n = self.nodes.len().max(16);
            self.grow(n);
        }
        let id = self.free;
        let n = &mut self.nodes[id as usize];
        self.free = n.parent;
        n.parent = NONE;
        n.child1 = NONE;
        n.child2 = NONE;
        n.height = 0;
        n.body = NONE;
        id
    }

    fn free_node(&mut self, id: u32) {
        let n = &mut self.nodes[id as usize];
        n.parent = self.free;
        n.height = -1;
        n.body = NONE;
        self.free = id;
    }

    pub fn create_proxy(&mut self, aabb: Aabb, body: u32) -> u32 {
        let id = self.alloc_node();
        {
            let n = &mut self.nodes[id as usize];
            n.aabb = aabb;
            n.body = body;
            n.height = 0;
        }
        self.insert_leaf(id);
        id
    }

    pub fn destroy_proxy(&mut self, id: u32) {
        self.remove_leaf(id);
        self.free_node(id);
    }

    /// Replace the fat AABB of a proxy (reinsertion).
    pub fn move_proxy(&mut self, id: u32, aabb: Aabb) {
        self.remove_leaf(id);
        self.nodes[id as usize].aabb = aabb;
        self.insert_leaf(id);
    }

    pub fn fat_aabb(&self, id: u32) -> Aabb {
        self.nodes[id as usize].aabb
    }

    pub fn height(&self) -> i32 {
        if self.root == NONE {
            0
        } else {
            self.nodes[self.root as usize].height
        }
    }

    /// Call `f(body)` for every leaf whose fat AABB overlaps `aabb`.
    #[inline]
    pub fn query(&mut self, aabb: &Aabb, mut f: impl FnMut(u32)) {
        if self.root == NONE {
            return;
        }
        let mut stack = std::mem::take(&mut self.stack);
        stack.clear();
        stack.push(self.root);
        while let Some(id) = stack.pop() {
            let n = &self.nodes[id as usize];
            if !n.aabb.overlaps(aabb) {
                continue;
            }
            if n.is_leaf() {
                f(n.body);
            } else {
                stack.push(n.child1);
                stack.push(n.child2);
            }
        }
        self.stack = stack;
    }

    fn insert_leaf(&mut self, leaf: u32) {
        if self.root == NONE {
            self.root = leaf;
            self.nodes[leaf as usize].parent = NONE;
            return;
        }
        // Find the best sibling (Box2D branch-and-descend cost heuristic).
        let leaf_aabb = self.nodes[leaf as usize].aabb;
        let mut index = self.root;
        while !self.nodes[index as usize].is_leaf() {
            let n = self.nodes[index as usize];
            let area = n.aabb.perimeter();
            let combined = n.aabb.union(&leaf_aabb).perimeter();
            let cost = 2.0 * combined;
            let inherit = 2.0 * (combined - area);
            let child_cost = |c: u32| {
                let cn = &self.nodes[c as usize];
                let u = leaf_aabb.union(&cn.aabb);
                if cn.is_leaf() {
                    u.perimeter() + inherit
                } else {
                    u.perimeter() - cn.aabb.perimeter() + inherit
                }
            };
            let c1 = child_cost(n.child1);
            let c2 = child_cost(n.child2);
            if cost < c1 && cost < c2 {
                break;
            }
            index = if c1 < c2 { n.child1 } else { n.child2 };
        }
        let sibling = index;
        let old_parent = self.nodes[sibling as usize].parent;
        let new_parent = self.alloc_node();
        {
            let sib = self.nodes[sibling as usize];
            let np = &mut self.nodes[new_parent as usize];
            np.parent = old_parent;
            np.aabb = leaf_aabb.union(&sib.aabb);
            np.height = sib.height + 1;
            np.child1 = sibling;
            np.child2 = leaf;
        }
        if old_parent != NONE {
            let op = &mut self.nodes[old_parent as usize];
            if op.child1 == sibling {
                op.child1 = new_parent;
            } else {
                op.child2 = new_parent;
            }
        } else {
            self.root = new_parent;
        }
        self.nodes[sibling as usize].parent = new_parent;
        self.nodes[leaf as usize].parent = new_parent;
        self.refit_from(new_parent);
    }

    fn remove_leaf(&mut self, leaf: u32) {
        if leaf == self.root {
            self.root = NONE;
            return;
        }
        let parent = self.nodes[leaf as usize].parent;
        let grand = self.nodes[parent as usize].parent;
        let p = self.nodes[parent as usize];
        let sibling = if p.child1 == leaf { p.child2 } else { p.child1 };
        if grand != NONE {
            let g = &mut self.nodes[grand as usize];
            if g.child1 == parent {
                g.child1 = sibling;
            } else {
                g.child2 = sibling;
            }
            self.nodes[sibling as usize].parent = grand;
            self.free_node(parent);
            self.refit_from(grand);
        } else {
            self.root = sibling;
            self.nodes[sibling as usize].parent = NONE;
            self.free_node(parent);
        }
    }

    fn refit_from(&mut self, mut index: u32) {
        while index != NONE {
            index = self.balance(index);
            let n = self.nodes[index as usize];
            let (c1, c2) = (self.nodes[n.child1 as usize], self.nodes[n.child2 as usize]);
            let node = &mut self.nodes[index as usize];
            node.height = 1 + c1.height.max(c2.height);
            node.aabb = c1.aabb.union(&c2.aabb);
            index = node.parent;
        }
    }

    /// AVL-style rotation when the subtree under `a` is imbalanced. Returns the new subtree root.
    fn balance(&mut self, ia: u32) -> u32 {
        let a = self.nodes[ia as usize];
        if a.is_leaf() || a.height < 2 {
            return ia;
        }
        let (ib, ic) = (a.child1, a.child2);
        let bal = self.nodes[ic as usize].height - self.nodes[ib as usize].height;
        if bal > 1 {
            return self.rotate_up(ia, ic, ib, false);
        }
        if bal < -1 {
            return self.rotate_up(ia, ib, ic, true);
        }
        ia
    }

    /// Rotate child `ic` of `ia` up; `ib` is the other child. `c_is_child1` tells which slot of
    /// `ia` held `ic`.
    fn rotate_up(&mut self, ia: u32, ic: u32, ib: u32, c_is_child1: bool) -> u32 {
        let c = self.nodes[ic as usize];
        let (f, g) = (c.child1, c.child2);
        // Swap A and C.
        self.nodes[ic as usize].child1 = ia;
        self.nodes[ic as usize].parent = self.nodes[ia as usize].parent;
        self.nodes[ia as usize].parent = ic;
        let cp = self.nodes[ic as usize].parent;
        if cp != NONE {
            let pn = &mut self.nodes[cp as usize];
            if pn.child1 == ia {
                pn.child1 = ic;
            } else {
                pn.child2 = ic;
            }
        } else {
            self.root = ic;
        }
        let (keep, give) = if self.nodes[f as usize].height > self.nodes[g as usize].height { (f, g) } else { (g, f) };
        self.nodes[ic as usize].child2 = keep;
        if c_is_child1 {
            self.nodes[ia as usize].child1 = give;
        } else {
            self.nodes[ia as usize].child2 = give;
        }
        self.nodes[give as usize].parent = ia;
        let bn = self.nodes[ib as usize];
        let gn = self.nodes[give as usize];
        {
            let an = &mut self.nodes[ia as usize];
            an.aabb = bn.aabb.union(&gn.aabb);
            an.height = 1 + bn.height.max(gn.height);
        }
        let an = self.nodes[ia as usize];
        let kn = self.nodes[keep as usize];
        let cn = &mut self.nodes[ic as usize];
        cn.aabb = an.aabb.union(&kn.aabb);
        cn.height = 1 + an.height.max(kn.height);
        ic
    }

    /// Check structural invariants (tests).
    #[cfg(test)]
    pub fn validate(&self) -> usize {
        fn walk(t: &DynamicTree, id: u32, parent: u32) -> (i32, usize) {
            let n = &t.nodes[id as usize];
            assert_eq!(n.parent, parent);
            if n.is_leaf() {
                assert_eq!(n.height, 0);
                return (0, 1);
            }
            let (h1, l1) = walk(t, n.child1, id);
            let (h2, l2) = walk(t, n.child2, id);
            assert_eq!(n.height, 1 + h1.max(h2));
            assert!(n.aabb.contains(&t.nodes[n.child1 as usize].aabb));
            assert!(n.aabb.contains(&t.nodes[n.child2 as usize].aabb));
            (n.height, l1 + l2)
        }
        if self.root == NONE {
            return 0;
        }
        walk(self, self.root, NONE).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn tree_insert_move_remove_and_query() {
        let mut t = DynamicTree::with_capacity(8);
        let mut ids = Vec::new();
        for i in 0..200u32 {
            let p = Vec3::new((i % 20) as f32, (i / 20) as f32, 0.0);
            ids.push(t.create_proxy(Aabb::new(p, p + Vec3::splat(0.5)), i));
        }
        assert_eq!(t.validate(), 200);
        assert!(t.height() < 20, "tree stays balanced: {}", t.height());
        for (k, id) in ids.iter().enumerate().step_by(3) {
            let p = Vec3::new(k as f32 * 0.1, 50.0, 0.0);
            t.move_proxy(*id, Aabb::new(p, p + Vec3::splat(0.5)));
        }
        assert_eq!(t.validate(), 200);
        for id in ids.iter().skip(1).step_by(2) {
            t.destroy_proxy(*id);
        }
        assert_eq!(t.validate(), 100);
        let mut hits = Vec::new();
        // Body 2 stayed at (2, 0, 0); body 0 moved away, body 1 was destroyed.
        t.query(&Aabb::new(Vec3::new(1.9, -0.1, -0.1), Vec3::new(2.2, 0.2, 0.2)), |b| hits.push(b));
        assert_eq!(hits, vec![2]);
    }
}
