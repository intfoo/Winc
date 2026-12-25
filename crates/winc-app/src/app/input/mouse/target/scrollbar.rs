//! 判断鼠标命中了哪条滚动条、在何处抓取滑块，以及是否高亮滑块。

use super::*;
use crate::app::diff::DIFF_HSCROLL;

impl App {
    /// 鼠标在结果列表 `bar` 的滚动条上时返回它，见 [`Self::list_scrollbar_grab`]。
    pub(super) fn list_scrollbar_at(&self, bar: Scrollbar, x: f32, y: f32) -> Option<Target> {
        (self.list_scrollbar_grab(bar, x, y)).map(|grab| Target::Scrollbar(bar, grab))
    }

    /// 鼠标在搜索预览右侧的纵向滚动条或底部的水平滚动条上时返回它及抓取位置。
    pub(super) fn search_preview_scrollbar_at(&self, x: f32, y: f32) -> Option<Target> {
        let preview = self.hits.search_preview?;
        if preview.max_y > 0.0 {
            let track = preview.track;
            if track.contains(x, y)
                && x >= track.right() - SCROLLBAR_HIT
                && let Some(thumb) =
                    scrollbar_thumb(track, preview.y, preview.max_y + preview_track_view(track))
            {
                return Some(Target::Scrollbar(
                    Scrollbar::SearchPreviewY,
                    scrollbar_grab(y, thumb.y, thumb.h),
                ));
            }
        }
        if preview.max <= 0.0 {
            return None;
        }
        let track = preview.area;
        if !track.contains(x, y) || y < track.bottom() - SCROLLBAR_HIT {
            return None;
        }
        let thumb = hscrollbar_thumb(track, preview.scroll, track.w + preview.max)?;
        Some(Target::Scrollbar(
            Scrollbar::SearchPreview,
            scrollbar_grab(x, thumb.x, thumb.w),
        ))
    }

    /// 鼠标在位置浮窗预览右侧的纵向滚动条上时返回它及抓取位置。
    pub(super) fn places_preview_scrollbar_at(&self, x: f32, y: f32) -> Option<Target> {
        let preview = self.hits.places_preview.filter(|p| p.max_y > 0.0)?;
        let track = preview.track;
        if !track.contains(x, y) || x < track.right() - SCROLLBAR_HIT {
            return None;
        }
        let thumb = scrollbar_thumb(track, preview.y, preview.max_y + preview_track_view(track))?;
        Some(Target::Scrollbar(
            Scrollbar::PlacesPreview,
            scrollbar_grab(y, thumb.y, thumb.h),
        ))
    }

    /// 返回鼠标所在的可点击滚动条，以及此时按下后抓住滑块的位置。
    ///
    /// 抓取位置为到滑块起点的距离（逻辑像素）；点在滑块之外时抓住滑块中点，滑块跳到鼠标处。
    ///
    /// 滚动条紧贴区域的右边和下边，可点击范围为从该边向内 `SCROLLBAR_HIT`，宽于绘制的滑块。
    /// 只在区域内判断，区域外的标签和状态栏不受影响。内容无需滚动、没有滑块时返回 `None`。
    pub(super) fn scrollbar_at(&self, x: f32, y: f32) -> Option<(Scrollbar, f32)> {
        let grab = scrollbar_grab;
        if self.plugins.is_some()
            && let Some(doc) = self.page_at(x, y).or_else(|| self.docked_page_at(x, y))
        {
            let popover = self.hits.page_popover_at(x, y).map(|(rect, _)| rect);
            let (revision, view, ..) = self.page_hit_stamp(doc);
            return self
                .preview
                .pages
                .bars(doc, revision, view)
                .find(|b| {
                    b.clip.contains(x, y)
                        && x >= b.track.right() - SCROLLBAR_HIT
                        && popover.is_none_or(|pop| pop.contains(b.clip.x + 1.0, b.clip.y + 1.0))
                })
                .map(|b| (b.bar, grab(y, b.thumb.y, b.thumb.h)));
        }
        // 搜索视图的结果列表与文件树占用侧栏中的同一区域，先判断结果列表。
        if self.panel_shown() {
            let results = self.panel_parts().results;
            if results.contains(x, y) && x >= results.right() - SCROLLBAR_HIT {
                let content = (self.panels.global.rows().len() as f32 + 1.0) * TREE_ROW;
                let thumb = scrollbar_thumb(results, self.panels.global.scroll, content)?;
                return Some((Scrollbar::Panel, grab(y, thumb.y, thumb.h)));
            }
        }
        // Git 面板中日志的提交列表。
        if self.git_panel_shown() {
            let list = self.log_parts().list;
            if list.contains(x, y) && x >= list.right() - SCROLLBAR_HIT {
                let (scroll, content) = self.panel_log_extent();
                let thumb = scrollbar_thumb(list, scroll, content)?;
                return Some((Scrollbar::GitPanel, grab(y, thumb.y, thumb.h)));
            }
        }
        // 日志左侧的分支面板。
        if self.log_active() {
            let list = self.log_parts().branches;
            if list.w > 0.0 && list.contains(x, y) && x >= list.right() - SCROLLBAR_HIT {
                let content = self.git.log.branches_max + list.h;
                let thumb = scrollbar_thumb(list, self.git.log.branches_scroll, content)?;
                return Some((Scrollbar::LogBranches, grab(y, thumb.y, thumb.h)));
            }
        }
        // 已打开的编辑器列表。
        if self.open_editors_shown() {
            let list = self.open_editors_list();
            if list.contains(x, y) && x >= list.right() - SCROLLBAR_HIT {
                let content = self.open_editors_max_scroll() + list.h;
                let thumb = scrollbar_thumb(list, self.panels.open_editors.scroll, content)?;
                return Some((Scrollbar::OpenEditors, grab(y, thumb.y, thumb.h)));
            }
        }
        // 大纲的符号列表。
        if self.outline_shown() {
            let list = self.outline_list();
            if list.contains(x, y) && x >= list.right() - SCROLLBAR_HIT {
                let content = self.outline_max_scroll() + list.h;
                let thumb = scrollbar_thumb(list, self.panels.outline.scroll, content)?;
                return Some((Scrollbar::Outline, grab(y, thumb.y, thumb.h)));
            }
        }
        // 调试面板的三个列表。
        if let Some(pane) = self.debug_pane_at(x, y) {
            let list = self.debug_parts().list(pane);
            if x >= list.right() - SCROLLBAR_HIT {
                let (scroll, content) = (self.debug_scroll(pane), self.debug_content(pane));
                let thumb = scrollbar_thumb(list, scroll, content)?;
                return Some((Scrollbar::Debug(pane), grab(y, thumb.y, thumb.h)));
            }
        }
        // 问题面板的列表。
        if self.problems_tab_shown() {
            let list = self.problems_list();
            if list.contains(x, y) && x >= list.right() - SCROLLBAR_HIT {
                let thumb = scrollbar_thumb(list, self.problems_scroll(), self.problems_content())?;
                return Some((Scrollbar::Problems, grab(y, thumb.y, thumb.h)));
            }
        }
        // 提交视图中提交历史一组的各行。
        if self.commit_shown()
            && let Some(rows) = self.history_rows_area()
            && rows.contains(x, y)
            && x >= rows.right() - SCROLLBAR_HIT
        {
            let content = self.history_max_scroll() + rows.h;
            let thumb = scrollbar_thumb(rows, self.git.commit.history.drawer.scroll, content)?;
            return Some((Scrollbar::CommitHistory, grab(y, thumb.y, thumb.h)));
        }
        // Git 侧栏里正在显示的改动列表。
        if self.commit_shown() {
            let list = self.commit_parts().list;
            if list.contains(x, y) && x >= list.right() - SCROLLBAR_HIT {
                let content = self.commit_max_scroll() + list.h;
                let thumb = scrollbar_thumb(list, self.git.commit.scroll, content)?;
                return Some((Scrollbar::Commit, grab(y, thumb.y, thumb.h)));
            }
        }

        let tree = self.layout.tree;
        if self.panels.sidebar.visible && tree.contains(x, y) {
            let rows = self.editor.workspace.as_ref().map_or(0, |w| w.rows().len());
            let content = (rows as f32 + 1.0) * TREE_ROW;

            if x >= tree.right() - SCROLLBAR_HIT
                && let Some(thumb) = scrollbar_thumb(tree, self.panels.tree.scroll, content)
            {
                return Some((Scrollbar::Tree, grab(y, thumb.y, thumb.h)));
            }
            if y >= tree.bottom() - SCROLLBAR_HIT
                && let Some(thumb) =
                    hscrollbar_thumb(tree, self.panels.tree.scroll_x, self.panels.tree.content_w)
            {
                return Some((Scrollbar::TreeHorizontal, grab(x, thumb.x, thumb.w)));
            }
            return None;
        }

        if let Some((track, scroll, content)) = self.terminal_scrollbar()
            && track.contains(x, y)
            && self.terminal_shown_at(x, y)
            && x >= track.right() - SCROLLBAR_HIT
        {
            let thumb = scrollbar_thumb(track, scroll, content)?;
            return Some((Scrollbar::Terminal, grab(y, thumb.y, thumb.h)));
        }

        // 预览先于编辑区判断，因为仅预览时两者重叠。
        let preview = self.preview.markdown.area;
        // 标题列表覆盖在预览之上，先于预览判断；图钉按钮所在的位置不属于滚动条。
        let list = &self.preview.markdown.toc_list;
        let pin = crate::app::preview::markdown::TocTarget::Pin;
        if list.track.contains(x, y)
            && x >= list.track.right() - SCROLLBAR_HIT
            && hit(&self.hits.markdown_toc, x, y) != Some(pin)
            && let Some((scroll, content)) = list.scrollbar()
        {
            let thumb = scrollbar_thumb(list.track, scroll, content)?;
            return Some((Scrollbar::MarkdownToc, grab(y, thumb.y, thumb.h)));
        }
        if preview.contains(x, y) {
            // 比正文宽的表格的水平滚动条：位于表格显示区域的底边。
            if let Some(bar) = self.hits.markdown_table_bar
                && bar.track.contains(x, y)
                && y >= bar.track.bottom() - SCROLLBAR_HIT
                && let Some(thumb) =
                    hscrollbar_thumb(bar.track, self.markdown_table_scroll(bar.key), bar.content)
            {
                return Some((Scrollbar::MarkdownTable, grab(x, thumb.x, thumb.w)));
            }
            if x < preview.right() - SCROLLBAR_HIT {
                return None;
            }
            let scroll = self.preview.markdown.scroll();
            let thumb = scrollbar_thumb(preview, scroll, self.preview.markdown.height)?;
            return Some((Scrollbar::Markdown, grab(y, thumb.y, thumb.h)));
        }

        // 表格预览的滚动条位于单元格区域的右边和下边。
        if self.table_at(x, y) {
            let layout = &self.preview.table_layout;
            let (body, scroll) = (layout.body, self.table_scroll());
            if !body.contains(x, y) {
                return None;
            }
            let content = (
                body.w + layout.max_scroll.0,
                body.h + layout.max_scroll.1 as f32,
            );
            if x >= body.right() - SCROLLBAR_HIT {
                let thumb = scrollbar_thumb(body, scroll.1 as f32, content.1)?;
                return Some((Scrollbar::Table, grab(y, thumb.y, thumb.h)));
            }
            if y >= body.bottom() - SCROLLBAR_HIT {
                let thumb = hscrollbar_thumb(body, scroll.0, content.0)?;
                return Some((Scrollbar::TableHorizontal, grab(x, thumb.x, thumb.w)));
            }
            return None;
        }

        let strip = self.preview.pdf.strip;
        if strip.contains(x, y) {
            if x < strip.right() - SCROLLBAR_HIT {
                return None;
            }
            let (scroll, content) = (self.preview.pdf.strip_scroll, self.preview.pdf.strip_height);
            let thumb = scrollbar_thumb(strip, scroll, content)?;
            return Some((Scrollbar::PdfStrip, grab(y, thumb.y, thumb.h)));
        }
        let pdf = self.preview.pdf.area;
        if pdf.contains(x, y) {
            if x < pdf.right() - SCROLLBAR_HIT {
                return None;
            }
            let thumb = scrollbar_thumb(pdf, self.preview.pdf.scroll, self.preview.pdf.height)?;
            return Some((Scrollbar::Pdf, grab(y, thumb.y, thumb.h)));
        }

        let editor = self.scroll_track();
        let doc = self.editor.active()?;
        if editor.contains(x, y) && x >= editor.right() - SCROLLBAR_HIT {
            let scroll = (doc.scroll_line * f64::from(self.fonts.line_height)) as f32;
            let thumb = scrollbar_thumb(editor, scroll, self.content_height())?;
            return Some((Scrollbar::Editor, grab(y, thumb.y, thumb.h)));
        }

        // 差异的横向滚动条都在编辑区底部，合并差异计算其范围要遍历各段。
        if (self.combined_active() || doc.diff.is_some())
            && y < self.layout.editor.bottom() - SCROLLBAR_HIT
        {
            return None;
        }
        if let Some(bars) = self.diff_hscroll() {
            return DIFF_HSCROLL
                .iter()
                .enumerate()
                .find_map(|(side, &(_, bar))| {
                    let (track, thumb) = bars.thumb(side, doc.scroll_x)?;
                    (track.contains(x, y) && y >= track.bottom() - SCROLLBAR_HIT)
                        .then(|| (bar, grab(x, thumb.x, thumb.w)))
                });
        }

        if self.merge_panes_placed()
            && let Some(found) = DIFF_HSCROLL
                .iter()
                .enumerate()
                .find_map(|(side, &(_, bar))| {
                    let (track, scroll_x, max_x) = self.merge_side_hscroll(side)?;
                    let thumb = hscrollbar_thumb(track, scroll_x, track.w + max_x)?;
                    (track.contains(x, y) && y >= track.bottom() - SCROLLBAR_HIT)
                        .then(|| (bar, grab(x, thumb.x, thumb.w)))
                })
        {
            return Some(found);
        }

        let track = self.text_hscroll_track();
        if track.contains(x, y)
            && y >= track.bottom() - SCROLLBAR_HIT
            && let Some(thumb) = hscrollbar_thumb(track, doc.scroll_x, self.text_content_w)
        {
            return Some((Scrollbar::EditorHorizontal, grab(x, thumb.x, thumb.w)));
        }

        None
    }

    /// 滚动条滑块是否以加深的颜色绘制：鼠标位于滑块上，或正在拖动滑块。
    pub(crate) fn scrollbar_active(&self, bar: Scrollbar) -> bool {
        self.pointer.hover == Hover::Scrollbar(bar)
            || matches!(self.pointer.drag, Drag::Scrollbar { bar: dragged, .. } if dragged == bar)
    }
}

/// 抓取滑块的位置（到滑块起点的距离）；点在滑块之外时抓住滑块中点。
fn scrollbar_grab(pos: f32, start: f32, len: f32) -> f32 {
    if (start..start + len).contains(&pos) {
        pos - start
    } else {
        len / 2.0
    }
}

/// 预览区 `track` 中除去上下留白后可见的高度（逻辑像素）：纵向滚动条按它换算内容高度。
fn preview_track_view(track: cpui_render::Rect) -> f32 {
    (track.h - 2.0 * crate::app::workspace::search_dialog::PREVIEW_PAD).max(0.0)
}
