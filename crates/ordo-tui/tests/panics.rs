//! What a panic says is kept while the console has the screen. A process of its own: the hook is
//! the whole process's.

use ordo_tui::screen::Panics;

#[test]
fn a_panic_is_kept_with_its_thread_and_place_and_not_written() {
    let panics = Panics::keep();
    let flow = std::thread::Builder::new().name("flow-1".into());
    let flow = flow.spawn(|| panic!("on purpose"));
    assert!(flow.is_ok_and(|t| t.join().is_err()));
    let kept = panics.stop();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].starts_with("flow-1 panicked at "), "{kept:?}");
    assert!(kept[0].contains("tests") && kept[0].ends_with("on purpose"));
}
