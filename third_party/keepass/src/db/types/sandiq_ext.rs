//! Additions made for Sandiq (not part of upstream keepass 0.17.0).
//!
//! Upstream has no public way to move an entry from one database into another
//! together with its attachments and custom icons: attachments live in a
//! per-database pool and entries refer to them by position, so a plain clone of
//! an entry from database B points at the wrong (or no) data in database A.
//! Record-level merging needs exactly that operation, so it lives here.
//!
//! Nothing in this file touches encryption or the file format.

use std::collections::HashMap;

use crate::{
    db::{
        Attachment, AttachmentId, CustomIcon, CustomIconId, DestinationGroupNotFoundError, Entry, EntryId,
        Group, GroupId, Icon, Value,
    },
    Database,
};

impl Database {
    /// The ID of the root group.
    pub fn root_id(&self) -> GroupId {
        self.root
    }

    /// The parent group of an entry, if the entry exists.
    pub fn entry_parent_id(&self, id: EntryId) -> Option<GroupId> {
        self.entries.get(&id).map(|e| e.parent)
    }

    /// The parent group of a group (None for the root or a missing group).
    pub fn group_parent_id(&self, id: GroupId) -> Option<GroupId> {
        self.groups.get(&id).and_then(|g| g.parent)
    }

    /// Read access to an entry value without going through [crate::db::EntryRef].
    pub fn entry_value(&self, id: EntryId) -> Option<&Entry> {
        self.entries.get(&id)
    }

    /// Read access to a group value without going through [crate::db::GroupRef].
    pub fn group_value(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(&id)
    }

    /// The data of an attachment by ID.
    pub fn attachment_data(&self, id: AttachmentId) -> Option<&Value<Vec<u8>>> {
        self.attachments.get(&id).map(|a| &a.data)
    }

    /// A copy of `source`'s entry `id` (with its history) whose attachment IDs and
    /// custom icon IDs are valid in `self`: the attachment data and icons it uses are
    /// added to `self` (identical attachment data is reused, not duplicated).
    ///
    /// The returned entry is not yet part of `self`; insert it with [Database::put_entry].
    pub fn import_entry_from(&mut self, source: &Database, id: EntryId) -> Option<Entry> {
        let src = source.entries.get(&id)?;
        let mut entry = src.clone();
        self.remap_entry_refs(source, &mut entry);
        if let Some(history) = entry.history.as_mut() {
            for version in history.entries.iter_mut() {
                self.remap_entry_refs(source, version);
            }
        }
        Some(entry)
    }

    /// Imports a single (historical or current) entry version from `source`; see
    /// [Database::import_entry_from]. History of the given value is kept as is and
    /// also remapped.
    pub fn import_entry_value_from(&mut self, source: &Database, value: &Entry) -> Entry {
        let mut entry = value.clone();
        self.remap_entry_refs(source, &mut entry);
        if let Some(history) = entry.history.as_mut() {
            for version in history.entries.iter_mut() {
                self.remap_entry_refs(source, version);
            }
        }
        entry
    }

    fn remap_entry_refs(&mut self, source: &Database, entry: &mut Entry) {
        let mut remapped = HashMap::new();
        for (name, src_id) in entry.attachments.iter() {
            if let Some(src_att) = source.attachments.get(src_id) {
                let id = self.intern_attachment(&src_att.data);
                remapped.insert(name.clone(), id);
            }
        }
        entry.attachments = remapped;

        if let Some(Icon::Custom(icon_id)) = entry.icon.clone() {
            if !self.import_custom_icon_from(source, icon_id) {
                entry.icon = None;
            }
        }
    }

    /// Copies a custom icon from `source` if `self` does not have one with that ID.
    /// Returns false if neither database has it.
    pub fn import_custom_icon_from(&mut self, source: &Database, icon_id: CustomIconId) -> bool {
        if self.custom_icons.contains_key(&icon_id) {
            // keep the newer image if both have it
            if let (Some(mine), Some(theirs)) = (self.custom_icons.get(&icon_id), source.custom_icons.get(&icon_id)) {
                if theirs.last_modification_time > mine.last_modification_time && theirs.data != mine.data {
                    let mut icon = theirs.clone();
                    icon.entries.clear();
                    icon.groups.clear();
                    self.custom_icons.insert(icon_id, icon);
                }
            }
            return true;
        }
        match source.custom_icons.get(&icon_id) {
            Some(icon) => {
                let mut icon: CustomIcon = icon.clone();
                icon.entries.clear();
                icon.groups.clear();
                self.custom_icons.insert(icon_id, icon);
                true
            }
            None => false,
        }
    }

    /// Returns the ID of an attachment holding exactly `data`, adding one if needed.
    pub fn intern_attachment(&mut self, data: &Value<Vec<u8>>) -> AttachmentId {
        if let Some(existing) = self
            .attachments
            .values()
            .find(|a| a.data.get() == data.get() && a.data.is_protected() == data.is_protected())
        {
            return existing.id;
        }
        let id = AttachmentId::next_free(self);
        self.attachments.insert(
            id,
            Attachment {
                id,
                entries: Default::default(),
                data: data.clone(),
            },
        );
        id
    }

    /// Inserts `entry` into group `parent`, replacing an entry with the same ID if
    /// there is one (wherever it is). Attachment and icon IDs in `entry` must be
    /// valid in `self` (see [Database::import_entry_from]). Call
    /// [Database::rebuild_references] after a batch of changes.
    pub fn put_entry(&mut self, mut entry: Entry, parent: GroupId) -> Result<(), DestinationGroupNotFoundError> {
        if !self.groups.contains_key(&parent) {
            return Err(DestinationGroupNotFoundError(parent));
        }
        let id = entry.id;
        if let Some(old) = self.entries.get(&id) {
            let old_parent = old.parent;
            if old_parent != parent {
                if let Some(g) = self.groups.get_mut(&old_parent) {
                    g.entries.shift_remove(&id);
                }
            }
        }
        entry.parent = parent;
        if let Some(g) = self.groups.get_mut(&parent) {
            g.entries.insert(id);
        }
        self.entries.insert(id, entry);
        Ok(())
    }

    /// Removes an entry without recording it in the deleted objects. Attachments
    /// are cleaned up by [Database::rebuild_references]. Returns the removed entry.
    pub fn take_entry(&mut self, id: EntryId) -> Option<Entry> {
        let entry = self.entries.remove(&id)?;
        if let Some(g) = self.groups.get_mut(&entry.parent) {
            g.entries.shift_remove(&id);
        }
        for group in self.groups.values_mut() {
            if group.last_top_visible_entry == Some(id) {
                group.last_top_visible_entry = None;
            }
        }
        Some(entry)
    }

    /// A copy of `source`'s group `id` without its children, with its custom icon
    /// copied into `self`. Insert it with [Database::put_group].
    pub fn import_group_from(&mut self, source: &Database, id: GroupId) -> Option<Group> {
        let mut group = source.groups.get(&id)?.clone();
        group.groups.clear();
        group.entries.clear();
        if let Some(Icon::Custom(icon_id)) = group.icon.clone() {
            if !self.import_custom_icon_from(source, icon_id) {
                group.icon = None;
            }
        }
        Some(group)
    }

    /// Inserts a group under `parent`, or, if a group with that ID exists, replaces
    /// its own properties (name, notes, times, ...) and moves it under `parent`.
    /// Children of an existing group are kept; children listed in `group` are ignored.
    pub fn put_group(&mut self, mut group: Group, parent: GroupId) -> Result<(), DestinationGroupNotFoundError> {
        if !self.groups.contains_key(&parent) {
            return Err(DestinationGroupNotFoundError(parent));
        }
        let id = group.id;
        if id == self.root || id == parent {
            return Err(DestinationGroupNotFoundError(parent));
        }
        // refuse to create a cycle
        let mut cursor = Some(parent);
        while let Some(c) = cursor {
            if c == id {
                return Err(DestinationGroupNotFoundError(parent));
            }
            cursor = self.groups.get(&c).and_then(|g| g.parent);
        }
        if let Some(old) = self.groups.get(&id) {
            group.groups = old.groups.clone();
            group.entries = old.entries.clone();
            if let Some(old_parent) = old.parent {
                if old_parent != parent {
                    if let Some(g) = self.groups.get_mut(&old_parent) {
                        g.groups.shift_remove(&id);
                    }
                }
            }
        } else {
            group.groups.clear();
            group.entries.clear();
        }
        if let Some(last) = group.last_top_visible_entry {
            if !group.entries.contains(&last) {
                group.last_top_visible_entry = None;
            }
        }
        group.parent = Some(parent);
        if let Some(g) = self.groups.get_mut(&parent) {
            g.groups.insert(id);
        }
        self.groups.insert(id, group);
        Ok(())
    }

    /// Replaces the root group's own properties (name, notes, times, ...), keeping
    /// its ID and children.
    pub fn put_root_props(&mut self, mut group: Group) {
        let root = self.root;
        if let Some(old) = self.groups.get(&root) {
            group.groups = old.groups.clone();
            group.entries = old.entries.clone();
        }
        group.id = root;
        group.parent = None;
        self.groups.insert(root, group);
    }

    /// Removes an empty group (no entries, no subgroups) without recording it in
    /// the deleted objects. Returns false if the group is not empty, is the root or
    /// does not exist.
    pub fn take_empty_group(&mut self, id: GroupId) -> bool {
        if id == self.root {
            return false;
        }
        match self.groups.get(&id) {
            Some(g) if g.groups.is_empty() && g.entries.is_empty() => {}
            _ => return false,
        }
        if let Some(group) = self.groups.remove(&id) {
            if let Some(parent) = group.parent {
                if let Some(p) = self.groups.get_mut(&parent) {
                    p.groups.shift_remove(&id);
                }
            }
        }
        if self.meta.recyclebin_uuid == Some(id.uuid()) {
            self.meta.recyclebin_uuid = None;
        }
        true
    }

    /// Recomputes which entries use which attachment and custom icon, and drops
    /// attachments that nothing uses any more. Custom icons are kept (KeePassXC
    /// keeps unused icons too). Call after a batch of [Database::put_entry] /
    /// [Database::take_entry] / history edits and before saving.
    pub fn rebuild_references(&mut self) {
        for icon in self.custom_icons.values_mut() {
            icon.entries.clear();
            icon.groups.clear();
        }
        let mut icon_uses: Vec<(CustomIconId, Option<(EntryId, Option<usize>)>, Option<GroupId>)> = Vec::new();
        for entry in self.entries.values() {
            if let Some(Icon::Custom(icon)) = entry.icon {
                icon_uses.push((icon, Some((entry.id, None)), None));
            }
            if let Some(history) = &entry.history {
                for (i, version) in history.entries.iter().enumerate() {
                    if let Some(Icon::Custom(icon)) = version.icon {
                        icon_uses.push((icon, Some((entry.id, Some(i))), None));
                    }
                }
            }
        }
        for group in self.groups.values() {
            if let Some(Icon::Custom(icon)) = group.icon {
                icon_uses.push((icon, None, Some(group.id)));
            }
        }
        for (icon, entry_use, group_use) in icon_uses {
            if let Some(ci) = self.custom_icons.get_mut(&icon) {
                if let Some(e) = entry_use {
                    ci.entries.insert(e);
                }
                if let Some(g) = group_use {
                    ci.groups.insert(g);
                }
            }
        }
        self.remove_unused_attachments();
    }
}

impl Entry {
    /// The group this entry was in before it was moved (e.g. to the recycle bin).
    pub fn previous_parent_group(&self) -> Option<GroupId> {
        self.previous_parent_group
    }

    /// Set the group this entry was in before it was moved.
    pub fn set_previous_parent_group(&mut self, group: Option<GroupId>) {
        self.previous_parent_group = group;
    }

    /// Attachment names and IDs of this entry version.
    pub fn attachment_ids(&self) -> impl Iterator<Item = (&str, AttachmentId)> {
        self.attachments.iter().map(|(k, v)| (k.as_str(), *v))
    }

    /// Removes the attachment reference with this name from this entry version.
    /// The data stays in the database until [Database::rebuild_references].
    pub fn detach(&mut self, name: &str) -> bool {
        self.attachments.remove(name).is_some()
    }

    /// Mutable access to the history versions (newest first).
    pub fn history_versions_mut(&mut self) -> Option<&mut Vec<Entry>> {
        self.history.as_mut().map(|h| &mut h.entries)
    }

    /// A copy of this entry under a new random ID, without history. Attachment and
    /// icon IDs stay valid in the same database.
    pub fn duplicate_with_new_id(&self) -> Entry {
        let mut e = self.clone();
        e.id = EntryId::new();
        e.history = Some(Default::default());
        e
    }
}

impl Group {
    /// The group this group was in before it was moved.
    pub fn previous_parent_group(&self) -> Option<GroupId> {
        self.previous_parent_group
    }

    /// Set the group this group was in before it was moved.
    pub fn set_previous_parent_group(&mut self, group: Option<GroupId>) {
        self.previous_parent_group = group;
    }
}
