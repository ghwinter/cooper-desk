use crate::account::{self, Account, CliAccess};

#[derive(Clone)]
pub struct Profile {
    pub account: Account,
    pub remember: bool,
}

#[derive(Default)]
pub struct Profiles {
    pub items: Vec<Profile>,
}

impl Profiles {
    pub fn restore() -> Result<Self, String> {
        let items = account::load_saved()?
            .into_iter()
            .map(|account| Profile {
                account,
                remember: true,
            })
            .collect();
        Ok(Self { items })
    }

    pub fn active(&self) -> Option<&Account> {
        self.items.first().map(|p| &p.account)
    }

    pub fn select(&mut self, index: usize) {
        if index < self.items.len() {
            self.items[..=index].rotate_right(1);
        }
    }

    // Commit changes to the UI only after the local store accepted the update.
    fn replace(
        &mut self,
        next: Vec<Profile>,
        dirty: bool,
        save: impl FnOnce(&[Account]) -> Result<(), String>,
    ) -> Result<(), String> {
        if dirty {
            let saved: Vec<_> = next
                .iter()
                .filter(|p| p.remember)
                .map(|p| p.account.clone())
                .collect();
            save(&saved)?;
        }
        self.items = next;
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<(), String> {
        if index >= self.items.len() {
            return Err("找不到此邮箱。".into());
        }
        let mut next = self.items.clone();
        let removed = next.remove(index);
        self.replace(next, removed.remember, account::save)
    }

    pub fn add(&mut self, choices: &[(Account, bool)], remember: bool) -> Result<(), String> {
        self.merge(choices, remember, account::save)
    }

    pub fn set_access(&mut self, index: usize, access: CliAccess) -> Result<(), String> {
        let mut next = self.items.clone();
        let profile = next
            .get_mut(index)
            .filter(|p| p.remember)
            .ok_or("仅支持为已保存的邮箱设置助手权限。")?;
        if profile.account.cli == access {
            return Ok(());
        }
        profile.account.cli = access;
        self.replace(next, true, account::save)
    }

    fn merge(
        &mut self,
        choices: &[(Account, bool)],
        remember: bool,
        save: impl FnOnce(&[Account]) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut next = self.items.clone();
        let mut dirty = remember;
        let mut selected = 0;
        for (account, enabled) in choices.iter().rev() {
            if !enabled {
                continue;
            }
            if next.iter().any(|p| {
                p.account.id != account.id
                    && p.account.address.eq_ignore_ascii_case(&account.address)
            }) {
                return Err("这个地址已关联其他邮箱。请先核对并移除原记录。".into());
            }
            if let Some(index) = next.iter().position(|p| p.account.id == account.id) {
                dirty |= next.remove(index).remember;
            }
            next.insert(
                0,
                Profile {
                    account: account.clone(),
                    remember,
                },
            );
            selected += 1;
        }
        if selected == 0 {
            return Err("请至少选择一个邮箱。".into());
        }
        self.replace(next, dirty, save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(name: &str) -> Account {
        Account {
            cli: CliAccess::Off,
            address: format!("{name}@example.org"),
            id: format!("inb_{name}"),
            key: zeroize::Zeroizing::new(String::new()),
        }
    }
    #[test]
    fn session_only_is_never_written_when_other_inboxes_are_saved() {
        let mut book = Profiles::default();
        book.merge(&[(sample("one"), true)], false, |_| panic!())
            .unwrap();
        book.merge(
            &[(sample("two"), true), (sample("three"), false)],
            true,
            |saved| {
                assert_eq!(saved.len(), 1);
                assert_eq!(saved[0].id, "inb_two");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(book.items.len(), 2);
        book.select(1);
        assert_eq!(book.active().unwrap().id, "inb_one");
        book.remove(0).unwrap();
        assert_eq!(book.active().unwrap().id, "inb_two");
    }
    #[test]
    fn reconnecting_does_not_transfer_cli_permissions() {
        let mut book = Profiles::default();
        let mut old = sample("one");
        old.cli = CliAccess::Send;
        book.merge(&[(old, true)], true, |_| Ok(())).unwrap();
        book.merge(&[(sample("one"), true)], true, |saved| {
            assert_eq!(saved[0].cli, CliAccess::Off);
            Ok(())
        })
        .unwrap();
        assert_eq!(book.active().unwrap().cli, CliAccess::Off);
        book.merge(&[(sample("one"), true)], false, |_| Ok(()))
            .unwrap();
        assert!(book.set_access(0, CliAccess::Send).is_err());
    }
    #[test]
    fn duplicate_and_failed_updates_do_not_damage_the_book() {
        let mut book = Profiles::default();
        book.merge(&[(sample("one"), true)], true, |_| Ok(()))
            .unwrap();
        assert!(
            book.merge(&[(sample("two"), true)], true, |_| Err("offline".into()))
                .is_err()
        );
        assert_eq!(book.items.len(), 1);
        assert_eq!(book.active().unwrap().id, "inb_one");
        let mut conflicting = sample("alias");
        conflicting.address = "ONE@example.org".into();
        assert!(
            book.merge(&[(conflicting, true)], true, |_| panic!())
                .is_err()
        );
        book.merge(&[(sample("one"), true)], false, |saved| {
            assert!(saved.is_empty());
            Ok(())
        })
        .unwrap();
        assert_eq!(book.items.len(), 1);
        assert!(!book.items[0].remember);
    }
}
