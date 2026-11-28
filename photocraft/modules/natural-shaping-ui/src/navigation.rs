use egui::Ui;

pub const MENU: &str = "自然美型";
const RESULTS: &str = "对照与导出";
const MORE: &str = "更多工具";

pub const MENU_ITEMS: &[(&str, &str, &str)] = &[
    ("naturalShaping.open", "开始修图", "home"),
    ("naturalShaping.oneClick", "快速修图", "one-click"),
    ("naturalShaping.edgeWorkflow", "扩图与补全", "edge-workflow"),
    ("naturalShaping.results", "查看结果", "results"),
    ("naturalShaping.review", "版本对照", "review"),
    ("naturalShaping.delivery", "保存与导出", "delivery"),
    ("naturalShaping.tools", "浏览全部工具", "tools"),
    ("naturalShaping.retouch", "精修与复核", "retouch"),
    ("naturalShaping.geometry", "可控美型", "geometry"),
    ("naturalShaping.assist", "区域与蒙版助手", "assist"),
    ("naturalShaping.harmony", "联动与修复", "harmony"),
    ("naturalShaping.patch", "局部生成与回贴", "patch"),
    ("naturalShaping.photoWorkflow", "手动预设修图", "photo-workflow"),
    ("naturalShaping.edgeReturn", "边缘回贴", "edge-return"),
    ("naturalShaping.models", "模型与任务", "models"),
    ("naturalShaping.treatment", "方案与评审", "treatment"),
    ("naturalShaping.execution", "执行与复核", "execution"),
    ("naturalShaping.quality", "质量与返修", "quality"),
    ("naturalShaping.project", "项目与版本", "project"),
    ("naturalShaping.settings", "设置", "settings"),
];

const GROUPS: &[(&str, &[&str])] = &[
    ("蒙版与局部精修", &["retouch", "geometry", "assist", "harmony"]),
    ("生成与回贴", &["photo-workflow", "patch", "edge-return", "models"]),
    ("方案与返修", &["treatment", "execution", "quality"]),
    ("项目与设置", &["project", "settings"]),
];

fn label(tab: &str) -> &str {
    MENU_ITEMS.iter().find(|(_, _, page)| *page == tab).map_or(tab, |(_, name, _)| *name)
}

pub fn menu_path(tab: &str) -> Vec<String> {
    let mut path = vec![MENU.into()];
    if matches!(tab, "results" | "review" | "delivery") {
        path.push(RESULTS.into());
    } else if tab == "tools" {
        path.push(MORE.into());
    } else if let Some((group, _)) = GROUPS.iter().find(|(_, tabs)| tabs.contains(&tab)) {
        path.extend([MORE.into(), (*group).into()]);
    }
    path
}

pub(crate) fn bar(ui: &mut Ui, tab: &str) -> Option<&'static str> {
    let selected = match tab {
        "home" | "one-click" | "edge-workflow" => tab,
        "photo-workflow" => "one-click",
        "results" | "review" | "delivery" => "results",
        _ => "tools",
    };
    let mut destination = None;
    ui.horizontal_wrapped(|ui| {
        for (page, name) in [
            ("home", "开始"),
            ("one-click", label("one-click")),
            ("edge-workflow", label("edge-workflow")),
            ("results", RESULTS),
            ("tools", MORE),
        ] {
            if ui.selectable_label(selected == page, name).clicked() {
                destination = Some(page);
            }
        }
    });
    if matches!(tab, "review" | "delivery") {
        ui.horizontal(|ui| {
            for page in ["review", "delivery"] {
                if ui.selectable_label(page == tab, label(page)).clicked() {
                    destination = Some(page);
                }
            }
        });
    }
    destination
}

pub(crate) fn home(ui: &mut Ui) -> Option<&'static str> {
    ui.heading("开始修图");
    let mut destination = None;
    for (tab, name, description) in [
        ("one-click", "一键试修", "选照片，可选填一句要求，直接生成第一版。"),
        ("edge-workflow", label("edge-workflow"), "向画面外扩展，补齐背景、服装或道具边缘。"),
        ("results", RESULTS, "切换修前修后，确认效果后导出。"),
        ("project", "已有项目", "打开已有项目，继续编辑或查看版本。"),
    ] {
        ui.horizontal_wrapped(|ui| {
            if ui.button(name).clicked() {
                destination = Some(tab);
            }
            ui.label(description);
        });
    }
    destination
}

pub(crate) fn results(ui: &mut Ui, one_click_ready: bool, photo_ready: bool, edge_ready: bool) -> Option<&'static str> {
    ui.heading(RESULTS);
    let mut destination = None;
    if !one_click_ready && !photo_ready && !edge_ready {
        ui.label("快速修图或扩图产生候选后，可以回到这里查看结果。");
    }
    for (tab, name, visible) in [
        ("one-click", "查看一键试修结果", one_click_ready),
        ("recent-one-click", "打开上次试修", !one_click_ready),
        ("photo-workflow", "查看预设修图结果", photo_ready),
        ("edge-workflow", "查看扩图结果", edge_ready),
        ("review", label("review"), true),
        ("delivery", label("delivery"), true),
    ] {
        if visible && ui.button(name).clicked() {
            destination = Some(tab);
        }
    }
    destination
}

pub(crate) fn tools(ui: &mut Ui) -> Option<&'static str> {
    ui.heading(MORE);
    let mut destination = None;
    for (group, tabs) in GROUPS {
        ui.add_space(8.0);
        ui.strong(*group);
        ui.horizontal_wrapped(|ui| {
            for &tab in *tabs {
                if ui.button(label(tab)).clicked() {
                    destination = Some(tab);
                }
            }
        });
    }
    destination
}
