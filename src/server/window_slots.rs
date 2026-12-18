//! Which of our virtual displays are free. Kept free of Windows calls.

#[derive(Default)]
pub struct Slots {
    ours: Vec<String>,
    used: Vec<String>,
}

impl Slots {
    pub const fn new() -> Self {
        Self {
            ours: Vec::new(),
            used: Vec::new(),
        }
    }

    /// Takes a display we plugged in earlier and no longer use.
    pub fn take_free(&mut self, present: &[String]) -> Option<String> {
        self.ours.retain(|n| present.contains(n));
        let name = self.ours.iter().find(|n| !self.used.contains(n))?.clone();
        self.used.push(name.clone());
        Some(name)
    }

    /// Takes the display that appeared since `before`.
    pub fn take_new(&mut self, before: &[String], present: &[String]) -> Option<String> {
        let name = present.iter().find(|n| !before.contains(n))?.clone();
        self.ours.push(name.clone());
        self.used.push(name.clone());
        Some(name)
    }

    pub fn release(&mut self, name: &str) {
        self.used.retain(|n| n != name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_released_display_is_reused() {
        let mut s = Slots::default();
        assert_eq!(s.take_new(&names(&["a"]), &names(&["a", "b"])).as_deref(), Some("b"));
        assert_eq!(s.take_free(&names(&["a", "b"])), None);
        s.release("b");
        assert_eq!(s.take_free(&names(&["a", "b"])).as_deref(), Some("b"));
    }

    #[test]
    fn a_display_of_the_user_is_never_taken() {
        let mut s = Slots::default();
        assert_eq!(s.take_free(&names(&["user"])), None);
    }

    #[test]
    fn an_unplugged_display_is_forgotten() {
        let mut s = Slots::default();
        s.take_new(&[], &names(&["b"]));
        s.release("b");
        assert_eq!(s.take_free(&[]), None);
        // The same name coming back is not ours any more.
        assert_eq!(s.take_free(&names(&["b"])), None);
    }
}
