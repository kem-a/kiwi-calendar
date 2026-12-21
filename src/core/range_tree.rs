// gcal-range-tree.c
//
// Copyright (C) 2016-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

//! `GcalRangeTree` is an augmented AVL tree implemented to be able to handle time ranges
//! rather than point values. This tree is used by `GcalWeekGrid` to store events according
//! to their start and end times.
//!
//! Conforming to the overall standard of iCal and Calendar, the start of a range is
//! inclusive but the end of the range is always exclusive.
//!
//! Stored data are any `T: Clone + PartialEq` (`glib::Object`s compare by identity; wrap shared
//! plain structs in a type comparing with `Rc::ptr_eq`). The tree holds a strong reference
//! to each entry and drops it on removal, which replaces the C destroy notify.

use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;


use crate::core::range::{GcalRange, GcalRangeOverlap, GcalRangePosition};

pub const GCAL_TRAVERSE_CONTINUE: bool = false;
pub const GCAL_TRAVERSE_STOP: bool = true;

/// The traversal orders of GLib's `GTraverseType` that the tree supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GTraverseType {
    InOrder,
    PreOrder,
    PostOrder,
}

struct Node<T> {
    left: Option<Box<Node<T>>>,
    right: Option<Box<Node<T>>>,
    range: GcalRange,
    hits: u16,
    height: i64,
    data_array: Vec<T>,
}

/// Refcounted, mutable range tree. Cloning shares the same tree (C `gcal_range_tree_ref`).
/// `Rc`, not `Arc`: the tree stays on the main thread. Generic over the data, so it is not a
/// GBoxed type (C registers one, but nothing uses the GType).
pub struct GcalRangeTree<T>(Rc<RefCell<Option<Box<Node<T>>>>>);

impl<T> Clone for GcalRangeTree<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for GcalRangeTree<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(None)))
    }
}

// Auxiliary methods
fn height<T: Clone + PartialEq>(n: &Option<Box<Node<T>>>) -> i64 {
    n.as_ref().map_or(0, |n| n.height)
}

fn update_height<T: Clone + PartialEq>(n: &mut Node<T>) {
    n.height = height(&n.left).max(height(&n.right)) + 1;
}

fn balance<T: Clone + PartialEq>(n: &Node<T>) -> i64 {
    height(&n.left) - height(&n.right)
}

fn node_new<T: Clone + PartialEq>(range: &GcalRange, data: T) -> Box<Node<T>> {
    Box::new(Node {
        left: None,
        right: None,
        range: range.clone(),
        hits: 1,
        height: 1,
        data_array: vec![data],
    })
}

// AVL rotations
fn rotate_left<T: Clone + PartialEq>(mut n: Box<Node<T>>) -> Box<Node<T>> {
    let mut tmp = n.right.take().expect("rotate_left needs a right child");
    n.right = tmp.left.take();

    // Update heights
    update_height(&mut n);
    tmp.left = Some(n);
    update_height(&mut tmp);

    tmp
}

fn rotate_right<T: Clone + PartialEq>(mut n: Box<Node<T>>) -> Box<Node<T>> {
    let mut tmp = n.left.take().expect("rotate_right needs a left child");
    n.left = tmp.right.take();

    // Update heights
    update_height(&mut n);
    tmp.right = Some(n);
    update_height(&mut tmp);

    tmp
}

fn hit_node<T: Clone + PartialEq>(mut n: Box<Node<T>>, data: T) -> Box<Node<T>> {
    n.hits += 1;
    n.data_array.push(data);
    n
}

fn rebalance<T: Clone + PartialEq>(mut n: Box<Node<T>>) -> Box<Node<T>> {
    update_height(&mut n);

    // Rotate the tree
    let node_balance = balance(&n);

    if node_balance > 1 {
        if let Some(left) = n.left.take() {
            n.left = Some(if height(&left.right) > height(&left.left) {
                rotate_left(left)
            } else {
                left
            });
        }

        return rotate_right(n);
    } else if node_balance < -1 {
        if let Some(right) = n.right.take() {
            n.right = Some(if height(&right.right) < height(&right.left) {
                rotate_right(right)
            } else {
                right
            });
        }

        return rotate_left(n);
    }

    n
}

fn insert<T: Clone + PartialEq>(n: Option<Box<Node<T>>>, range: &GcalRange, data: T) -> Box<Node<T>> {
    let Some(mut n) = n else {
        return node_new(range, data);
    };

    let result = range.compare(&n.range);

    if result < 0 {
        n.left = Some(insert(n.left.take(), range, data));
    } else if result > 0 {
        n.right = Some(insert(n.right.take(), range, data));
    } else {
        return hit_node(n, data);
    }

    rebalance(n)
}

// Remove

/// C `find_minimum()` + `delete_minimum()`: detaches the leftmost node of `n`.
/// Returns the minimum node and the rebalanced rest of the subtree.
fn take_minimum<T: Clone + PartialEq>(mut n: Box<Node<T>>) -> (Box<Node<T>>, Option<Box<Node<T>>>) {
    match n.left.take() {
        None => {
            let right = n.right.take();
            (n, right)
        }
        Some(left) => {
            let (min, rest) = take_minimum(left);
            n.left = rest;
            (min, Some(rebalance(n)))
        }
    }
}

fn delete_node<T: Clone + PartialEq>(mut n: Box<Node<T>>, data: &T) -> Option<Box<Node<T>>> {
    // Data that is not in this node leaves it untouched
    let Some(index) = n.data_array.iter().position(|d| d == data) else {
        return Some(n);
    };
    n.hits -= 1;
    n.data_array.remove(index);

    // Only remove the node when the hit count reaches zero
    if n.hits > 0 {
        return Some(n);
    }

    let left = n.left.take();
    let right = n.right.take();
    drop(n);

    let Some(right) = right else {
        return left;
    };

    let (mut min, rest) = take_minimum(right);
    min.right = rest;
    min.left = left;

    Some(rebalance(min))
}

fn remove_node<T: Clone + PartialEq>(n: Option<Box<Node<T>>>, range: &GcalRange, data: &T) -> Option<Box<Node<T>>> {
    let mut n = n?;

    let (_, position) = range.calculate_overlap(&n.range);

    match position {
        GcalRangePosition::Before => n.left = remove_node(n.left.take(), range, data),
        GcalRangePosition::Match => return delete_node(n, data),
        GcalRangePosition::After => n.right = remove_node(n.right.take(), range, data),
    }

    Some(rebalance(n))
}

// Traverse
fn run_traverse_func<T: Clone + PartialEq, F>(n: &Node<T>, func: &mut F) -> bool
where
    F: FnMut(&GcalRange, &T) -> bool,
{
    n.data_array
        .iter()
        .take(n.hits as usize)
        .any(|data| func(&n.range, data))
}

fn traverse<T: Clone + PartialEq, F>(n: &Option<Box<Node<T>>>, type_: GTraverseType, func: &mut F) -> bool
where
    F: FnMut(&GcalRange, &T) -> bool,
{
    let Some(n) = n else {
        return GCAL_TRAVERSE_CONTINUE;
    };

    if type_ == GTraverseType::PreOrder && run_traverse_func(n, func) {
        return GCAL_TRAVERSE_STOP;
    }

    if traverse(&n.left, type_, func) {
        return GCAL_TRAVERSE_STOP;
    }

    if type_ == GTraverseType::InOrder && run_traverse_func(n, func) {
        return GCAL_TRAVERSE_STOP;
    }

    if traverse(&n.right, type_, func) {
        return GCAL_TRAVERSE_STOP;
    }

    if type_ == GTraverseType::PostOrder && run_traverse_func(n, func) {
        return GCAL_TRAVERSE_STOP;
    }

    GCAL_TRAVERSE_CONTINUE
}

/// Shared check of the C gather functions, called in order: entries before `range` are
/// skipped, the first entry after it stops the traversal. `None` means the entry overlaps.
fn skip_or_stop(entry_range: &GcalRange, range: &GcalRange) -> Option<bool> {
    let (overlap, position) = entry_range.calculate_overlap(range);

    if overlap == GcalRangeOverlap::NoOverlap {
        if position == GcalRangePosition::Before {
            return Some(GCAL_TRAVERSE_CONTINUE);
        }
        if position == GcalRangePosition::After {
            return Some(GCAL_TRAVERSE_STOP);
        }
    }

    None
}

fn recursively_print_node_to_string<T: Clone + PartialEq>(n: &Option<Box<Node<T>>>, string: &mut String, depth: i64) {
    for _ in 0..depth * 2 {
        string.push_str("  ");
    }

    let Some(n) = n else {
        string.push_str("(null)\n");
        return;
    };

    let _ = writeln!(string, "Node {} (hits: {})", n.range, n.hits);

    recursively_print_node_to_string(&n.left, string, depth + 1);
    recursively_print_node_to_string(&n.right, string, depth + 1);
}

impl<T: Clone + PartialEq> GcalRangeTree<T> {
    pub fn new() -> GcalRangeTree<T> {
        GcalRangeTree::default()
    }

    /// As in C, the returned tree is a new, empty tree. Use `clone()` to share `self`.
    pub fn copy(&self) -> GcalRangeTree<T> {
        GcalRangeTree::new()
    }

    /// Adds the range into `self`, and attaches `data` to it. It is possible to have
    /// multiple entries in the same interval, in which case the interval will have a
    /// reference counting like behavior.
    pub fn add_range(&self, range: &GcalRange, data: T) {
        let mut root = self.0.borrow_mut();
        *root = Some(insert(root.take(), range, data));
    }

    /// Removes (or decreases the reference count) of the given interval.
    pub fn remove_range(&self, range: &GcalRange, data: &T) {
        let mut root = self.0.borrow_mut();
        *root = remove_node(root.take(), range, data);
    }

    /// Removes the first instance of `data` found in the range tree.
    pub fn remove_data(&self, data: &T) {
        let mut found = None;

        self.traverse(GTraverseType::InOrder, |range, entry| {
            if entry == data {
                found = Some(range.clone());
                return GCAL_TRAVERSE_STOP;
            }
            GCAL_TRAVERSE_CONTINUE
        });

        if let Some(range) = found {
            self.remove_range(&range, data);
        }
    }

    /// Traverses `self` calling `func` according to `type_`. `func` returns
    /// `GCAL_TRAVERSE_STOP` to stop. It must not modify the tree.
    pub fn traverse<F>(&self, type_: GTraverseType, mut func: F)
    where
        F: FnMut(&GcalRange, &T) -> bool,
    {
        traverse(&self.0.borrow(), type_, &mut func);
    }

    /// Retrieves all the data currently stored in `self`.
    pub fn all_data(&self) -> Vec<T> {
        let mut data = Vec::new();

        self.traverse(GTraverseType::InOrder, |_, entry| {
            data.push(entry.clone());
            GCAL_TRAVERSE_CONTINUE
        });

        data
    }

    /// Retrieves the data of every node within `range`. Empty where C returns NULL.
    pub fn data_at_range(&self, range: &GcalRange) -> Vec<T> {
        let mut data = Vec::new();

        self.traverse(GTraverseType::InOrder, |entry_range, entry| {
            if let Some(result) = skip_or_stop(entry_range, range) {
                return result;
            }

            data.push(entry.clone());
            GCAL_TRAVERSE_CONTINUE
        });

        data
    }

    pub fn has_entries_at_range(&self, range: &GcalRange) -> bool {
        let mut has_entries = false;

        self.traverse(GTraverseType::InOrder, |entry_range, _| {
            if let Some(result) = skip_or_stop(entry_range, range) {
                return result;
            }

            has_entries = true;
            GCAL_TRAVERSE_STOP
        });

        has_entries
    }

    /// Counts the number of entries available in the given range.
    pub fn count_entries_at_range(&self, range: &GcalRange) -> u64 {
        let mut counter = 0;

        self.traverse(GTraverseType::InOrder, |entry_range, _| {
            if let Some(result) = skip_or_stop(entry_range, range) {
                return result;
            }

            counter += 1;
            GCAL_TRAVERSE_CONTINUE
        });

        counter
    }

    /// Prints `self`. This is only useful for debugging purposes. There are no guarantees
    /// about the format, except that it's human-readable.
    pub fn print(&self) {
        let mut string = String::new();
        recursively_print_node_to_string(&self.0.borrow(), &mut string, 0);

        glib::g_print!("{}", string);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::range::GcalRangeType;

    /// Checks AVL heights and balance, and the in-order sort. Returns (height, entries).
    fn check<T: Clone + PartialEq>(n: &Option<Box<Node<T>>>, last: &mut Option<GcalRange>) -> (i64, usize) {
        let Some(n) = n else { return (0, 0) };
        let (left_height, left_entries) = check(&n.left, last);
        if let Some(last) = last {
            assert!(last.compare(&n.range) < 0);
        }
        *last = Some(n.range.clone());
        let (right_height, right_entries) = check(&n.right, last);
        assert_eq!(n.height, left_height.max(right_height) + 1);
        assert!((left_height - right_height).abs() <= 1);
        (n.height, left_entries + right_entries + n.hits as usize)
    }

    #[test]
    fn range_tree_stays_balanced() {
        crate::testing::init();

        let tree = GcalRangeTree::new();
        let base = glib::DateTime::from_utc(2020, 1, 1, 0, 0, 0.0).unwrap();
        let mut seed = 12345u32;
        let mut entries = Vec::new();

        for _ in 0..300 {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            let start = base.add_hours((seed >> 8) as i32 % 500).unwrap();
            let end = start.add_hours((seed >> 4) as i32 % 5).unwrap();
            let range = GcalRange::new(&start, &end, GcalRangeType::Default).unwrap();
            let data = glib::Object::new::<glib::Object>();
            tree.add_range(&range, data.clone());
            entries.push((range, data));
            assert_eq!(check(&tree.0.borrow(), &mut None).1, entries.len());
        }

        while !entries.is_empty() {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            let (range, data) = entries.swap_remove((seed >> 8) as usize % entries.len());
            tree.remove_range(&range, &data);
            assert_eq!(check(&tree.0.borrow(), &mut None).1, entries.len());
        }
        assert!(tree.0.borrow().is_none());
    }
}
