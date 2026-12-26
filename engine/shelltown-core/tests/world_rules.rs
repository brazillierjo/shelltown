//! Stable theme assignment, persistent layout, tools.
use shelltown_core::layout::{
    next_room_slot, seats_for, smallest_free_seat, RoomSlot, ROOMS_PER_ROW,
};
use shelltown_core::protocol::{ToolIcon, ToolStatKind};
use shelltown_core::theme::{is_known_theme, theme_for, PROJECT_THEMES};
use shelltown_core::tools::{classify_tool, tool_id};

#[test]
fn theme_is_stable_for_a_project_and_spreads_across_rooms() {
    let a = theme_for("prj_aaaa", &[]);
    assert_eq!(a, theme_for("prj_aaaa", &[]), "same project, same theme");
    assert!(PROJECT_THEMES.contains(&a));
    assert_ne!(a, "pause", "the break room keeps its theme");

    // The least used theme goes first: eight projects, eight themes.
    let mut used: Vec<&str> = Vec::new();
    for i in 0..8 {
        let t = theme_for(&format!("prj_{i}"), &used);
        assert!(!used.contains(&t), "theme {t} reused too early");
        used.push(t);
    }
    assert_eq!(used.len(), PROJECT_THEMES.len());
}

#[test]
fn theme_list_is_the_one_of_the_renderer() {
    for t in [
        "bois",
        "studio",
        "bistrot",
        "asie",
        "trattoria",
        "loft",
        "deco",
        "nuit",
        "pause",
    ] {
        assert!(is_known_theme(t), "{t}");
    }
    assert!(!is_known_theme("../evil"));
    assert!(!is_known_theme("inconnu"));
}

fn slot(row: u64, order: u64) -> RoomSlot {
    RoomSlot { row, order }
}

#[test]
fn new_room_never_moves_the_others() {
    // The first project follows the break room, at order 0 of row 0.
    let mut taken = vec![slot(0, 0)];
    assert_eq!(next_room_slot(&taken), slot(0, 1));
    for order in 1..ROOMS_PER_ROW {
        taken.push(slot(0, order));
    }
    // Full row: open the next one, without touching the first.
    assert_eq!(next_room_slot(&taken), slot(1, 0));
    taken.push(slot(1, 0));
    assert_eq!(next_room_slot(&taken), slot(1, 1));
}

#[test]
fn removed_room_keeps_its_slot_reserved() {
    // A removed room (order 3 missing) does not cause a reorder: the next one goes after the greatest.
    let taken = vec![slot(0, 0), slot(0, 1), slot(0, 2), slot(0, 4)];
    assert_eq!(next_room_slot(&taken), slot(0, 5));
}

#[test]
fn seats_grow_by_modules_of_four() {
    assert_eq!(seats_for(0, None), 4);
    assert_eq!(seats_for(1, None), 4);
    assert_eq!(seats_for(4, None), 4);
    assert_eq!(seats_for(5, None), 8);
    assert_eq!(seats_for(9, None), 12);
    // A high occupied seat prevents the room from shrinking below it.
    assert_eq!(seats_for(1, Some(6)), 8);
}

#[test]
fn seat_is_the_smallest_free_one() {
    assert_eq!(smallest_free_seat(&[]), 0);
    assert_eq!(smallest_free_seat(&[0, 1, 3]), 2);
    assert_eq!(smallest_free_seat(&[1, 2]), 0);
}

#[test]
fn tools_get_generic_icons_and_hostile_names_stay_inside_the_id_pattern() {
    let cases = [
        ("Bash", ToolIcon::Terminal, ToolStatKind::Builtin, None),
        ("Read", ToolIcon::FileRead, ToolStatKind::Builtin, None),
        ("Edit", ToolIcon::FileEdit, ToolStatKind::Builtin, None),
        ("Write", ToolIcon::FileWrite, ToolStatKind::Builtin, None),
        ("Grep", ToolIcon::FileSearch, ToolStatKind::Builtin, None),
        ("Glob", ToolIcon::FileSearch, ToolStatKind::Builtin, None),
        (
            "WebSearch",
            ToolIcon::WebSearch,
            ToolStatKind::Builtin,
            None,
        ),
        ("WebFetch", ToolIcon::WebFetch, ToolStatKind::Builtin, None),
        ("Agent", ToolIcon::Agent, ToolStatKind::Builtin, None),
        ("Task", ToolIcon::Agent, ToolStatKind::Builtin, None),
        ("TodoWrite", ToolIcon::TaskList, ToolStatKind::Builtin, None),
        ("ExitPlanMode", ToolIcon::Plan, ToolStatKind::Builtin, None),
        (
            "AskUserQuestion",
            ToolIcon::Question,
            ToolStatKind::Builtin,
            None,
        ),
        (
            "NotebookEdit",
            ToolIcon::Notebook,
            ToolStatKind::Builtin,
            None,
        ),
        ("Skill", ToolIcon::Skill, ToolStatKind::Builtin, None),
        (
            "SendMessage",
            ToolIcon::Message,
            ToolStatKind::Builtin,
            None,
        ),
        (
            "EnterWorktree",
            ToolIcon::Worktree,
            ToolStatKind::Builtin,
            None,
        ),
        (
            "CronCreate",
            ToolIcon::Schedule,
            ToolStatKind::Builtin,
            None,
        ),
        (
            "mcp__serveur__outil",
            ToolIcon::Mcp,
            ToolStatKind::McpTool,
            Some("serveur"),
        ),
        ("OutilInconnu", ToolIcon::Generic, ToolStatKind::Other, None),
    ];
    for (name, icon, kind, server) in cases {
        let got = classify_tool(name);
        assert_eq!(got.icon, icon, "{name}");
        assert_eq!(got.kind, kind, "{name}");
        assert_eq!(got.mcp_server.as_deref(), server, "{name}");
    }
    assert_eq!(tool_id("Bash"), "tol_bash");
    for hostile in [
        "../../x",
        "mcp__é__\u{1b}[2J",
        &"a".repeat(500),
        "",
        "a b;c",
    ] {
        let id = tool_id(hostile);
        assert!(id.starts_with("tol_"), "{id}");
        let tail = &id[4..];
        assert!(!tail.is_empty() && tail.len() <= 64, "{id}");
        assert!(
            tail.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "{id}"
        );
    }
    assert_ne!(
        tool_id("a b"),
        tool_id("a_b"),
        "two different names are not confused"
    );
}
