//! 快速打开面板（⌘P）的测试：匹配与排序、最近打开、选区预填、`文件:行:列` 跳转、选中项的移动、
//! 滚动、滚动条与卡片高度动画。

use super::*;

/// 选中的是只在最近打开中的文件（被忽略）时后台换了文件表：换表以后仍选中它，回车打开的
/// 还是它。
#[test]
fn rewalking_keeps_a_selected_history_only_file() {
    let dir = sample_folder("picker-rewalk-history");
    let project = dir.join("workspace");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join(".gitignore"), ".env*\n").unwrap();
    std::fs::write(project.join(".env"), "").unwrap();
    for name in ["env.txt", "envoy.txt", "venv.txt"] {
        std::fs::write(project.join(name), "").unwrap();
    }
    let mut app = app_with(&project, false);
    let root = app.editor.root().unwrap().to_path_buf();
    app.open_path(&root.join(".env"));
    app.close_tab(app.editor.active.unwrap());
    app.open_picker();
    app.overlays.picker.input.set_text("env");
    app.picker_refresh();
    let picker = &app.overlays.picker;
    let selected = (picker.hits.iter())
        .position(|&i| picker.index.absolute(i).as_deref() == Some(root.join(".env").as_path()))
        .unwrap();
    app.overlays.picker.selected = selected;

    app.overlays.picker.index.refresh();
    for _ in 0..500 {
        app.picker_indexed();
        if app.overlays.picker.index.is_ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.overlays.picker.index.is_ready());
    let picker = &app.overlays.picker;
    let chosen = picker.hits.get(picker.selected).copied();
    let path = chosen.and_then(|i| picker.index.absolute(i));
    assert_eq!(path.as_deref(), Some(root.join(".env").as_path()));
    app.picker_accept();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_deref(), Some(root.join(".env").as_path()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 位置浮窗：预览默认显示，可以上下滚动到整个文件，换了选中项回到匹配行；四边四角可以拖动调整
/// 大小，尺寸在会话内记住。
#[test]
fn the_places_popup_previews_the_whole_file_and_resizes() {
    use crate::app::editor::definition::{Place, PlacesKind};

    let dir = sample_folder("picker-places-preview");
    let path = dir.join("long.txt");
    let text: String = (0..400).map(|i| format!("line {i}\n")).collect();
    std::fs::write(&path, text).unwrap();

    let mut app = app_with(&dir, false);
    app.open_path(&path);
    paint(&mut app);

    let place = |line: usize| Place {
        path: path.clone(),
        relative: "long.txt".to_owned(),
        line,
        col: Some(0),
        protocol_range: None,
        preview: format!("line {line}"),
        marks: std::iter::once(0..4).collect(),
    };
    app.show_places_in(
        PlacesKind::Usages,
        "line".to_owned(),
        vec![place(10), place(300)],
        false,
    );
    paint(&mut app);

    // 预览默认显示：列表之下带预览区，整个文件都可以滚动。
    assert!(app.overlays.picker.preview.1 > 0.0);
    let shown = app.hits.places_preview.expect("预览区应记录几何");
    assert!(shown.max_y > 0.0, "整个文件都可以滚动");

    // 滚轮落在预览的代码上滚动预览，而不是列表。
    let (x, y) = (
        shown.track.x + shown.track.w / 2.0,
        shown.track.y + shown.track.h / 2.0,
    );
    let target = app.scroll_target_at(x, y);
    app.scroll_target_by(target, (x, y), false, (0.0, -shown.track.h));
    paint(&mut app);
    let scrolled = app.hits.places_preview.expect("滚动后仍有几何");
    assert!(scrolled.y > 0.0, "预览应向下滚动，y={}", scrolled.y);

    // 换了选中项：回到匹配行居中。
    app.overlays.picker.selected = 1;
    paint(&mut app);
    assert!(app.overlays.picker.preview.0.y.is_none());

    // 浮窗外扩的一圈可以拖动调整大小：只移动被拖的那条边，对边不动。
    let rect = app.layout.picker;
    let (ex, ey) = (rect.right() + 2.0, rect.y + rect.h / 2.0);
    assert_eq!(app.places_edge_at(ex, ey), Some((1, 0)));
    app.on_mouse_move(ex, ey);
    app.on_mouse_down(MouseButton::Left);
    assert!(matches!(app.pointer.drag, Drag::PlacesEdge { .. }));
    app.on_mouse_move(ex + 60.0, ey);
    app.on_mouse_up(MouseButton::Left);
    let resized = app.layout.picker;
    assert!(
        resized.w > rect.w,
        "右边缘应向右移动：{} -> {}",
        rect.w,
        resized.w
    );
    assert_eq!(resized.x, rect.x, "对边不动");
    assert!(app.overlays.picker.places_size.is_some());

    // 关闭后重开：尺寸沿用（拖出的宽度不退回默认宽度）。
    app.close_picker();
    app.show_places_in(
        PlacesKind::Usages,
        "line".to_owned(),
        vec![place(10)],
        false,
    );
    paint(&mut app);
    assert!(app.overlays.picker.places_size.is_some());
    assert!(
        (app.layout.picker.w - resized.w).abs() < 1.0,
        "重开后沿用拖出的宽度：{} -> {}",
        resized.w,
        app.layout.picker.w
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 位置浮窗的结果行与「在文件中查找」一致：单击只选中（浮窗留着），双击才打开；预览默认显示，
/// 按住标题行可以拖动浮窗。
#[test]
fn a_single_click_selects_a_place_and_a_double_click_opens_it() {
    use crate::app::editor::definition::{Place, PlacesKind};

    let dir = sample_folder("picker-places-click");
    let path = dir.join("two.txt");
    std::fs::write(&path, "one\ntwo\n").unwrap();

    let mut app = app_with(&dir, false);
    app.open_path(&path);
    paint(&mut app);

    let place = |line: usize| Place {
        path: path.clone(),
        relative: "two.txt".to_owned(),
        line,
        col: Some(0),
        protocol_range: None,
        preview: format!("line {line}"),
        marks: std::iter::once(0..4).collect(),
    };
    app.show_places_in(
        PlacesKind::Usages,
        "one".to_owned(),
        vec![place(0), place(1)],
        false,
    );
    paint(&mut app);
    assert!(app.overlays.picker.preview.1 > 0.0, "预览默认显示");

    // 按住标题行拖动：浮窗跟着鼠标移动，大小不变。
    let bar = crate::app::workspace::picker::picker_parts(&app, app.layout.picker).bar;
    let before = app.layout.picker;
    let (bx, by) = (bar.x + 40.0, bar.y + bar.h / 2.0);
    app.on_mouse_move(bx, by);
    app.on_mouse_down(MouseButton::Left);
    assert!(matches!(app.pointer.drag, Drag::PlacesTitle { .. }));
    app.on_mouse_move(bx + 30.0, by + 20.0);
    app.on_mouse_up(MouseButton::Left);
    let moved = app.layout.picker;
    assert!(
        (moved.x - before.x - 30.0).abs() < 1.0,
        "浮窗跟着鼠标移动：{} -> {}",
        before.x,
        moved.x
    );
    assert!(
        (moved.y - before.y - 20.0).abs() < 1.0,
        "浮窗跟着鼠标移动：{} -> {}",
        before.y,
        moved.y
    );
    assert_eq!((moved.w, moved.h), (before.w, before.h), "拖动不改变大小");

    // 单击一行：只选中，浮窗留着。鼠标移到这一行上不改变选中项。
    let parts = crate::app::workspace::picker::picker_parts(&app, app.layout.picker);
    let row = parts.row(1, app.overlays.picker.scroll);
    let at = (row.x + 24.0, row.y + row.h / 2.0);
    app.on_mouse_move(at.0, at.1);
    assert_eq!(app.overlays.picker.selected, 0, "悬停不改变选中项");
    click(&mut app, at);
    assert!(app.overlays.picker.open, "单击不关闭浮窗");
    assert_eq!(app.overlays.picker.selected, 1);

    // 同一处再点一次（双击）：打开并关闭浮窗。
    click(&mut app, at);
    assert!(!app.overlays.picker.open, "双击打开并关闭浮窗");

    let _ = std::fs::remove_dir_all(&dir);
}
