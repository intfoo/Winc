//! 一处位置周围代码的预览：读取、着色和缓存，对话框、辅助栏和位置浮窗共用。
//!
//! 预览可以上下滚动到整个文件的任何一行：打开着的文件直接读文档（未保存的修改也在其中），
//! 未打开的文件把整份文本（大文件只留行索引，内容仍在磁盘上）和按语言创建的着色器缓存起来，
//! 滚动时只取可见的几行，不再反复打开文件。

use std::path::PathBuf;
use std::sync::mpsc;

use winc_core::Lines;
use winc_editor::{Content, Document, DocumentId};
use winc_syntax::{Highlighter, Language, Token};

use super::*;

/// 后台读回的未打开文件：整份文本和它的语言；读不到时为 `None`。
type Loaded = Option<(Content, &'static Language)>;

/// 取窗口时在可见行数之外多取的行数：滚动时不至于每滚一点就重读。
const WINDOW_EXTRA: usize = 8;

/// 选中处周围代码的预览。
#[derive(Default)]
pub(crate) struct Preview {
    context: Option<Context>,
    /// 代码的横向滚动量（逻辑像素），`None` 时自动滚到露出匹配，换了选中处时恢复为 `None`。
    pub(crate) x: Option<f32>,
    /// 代码的纵向滚动量（逻辑像素），`None` 时让选中的一行居中，换了选中处时恢复为 `None`。
    pub(crate) y: Option<f32>,
}

/// 预览中可以绘制的内容。
#[derive(Clone, Copy)]
pub(crate) struct PreviewLines<'a> {
    /// 选中处的行号（从 0 起）。
    pub(crate) at: usize,
    /// `lines` 首行的行号（从 0 起）。
    pub(crate) first: usize,
    pub(crate) lines: &'a [String],
    pub(crate) tokens: &'a [Vec<Token>],
    /// 整个文件的行数。
    pub(crate) total: usize,
    /// 此刻的纵向滚动量（逻辑像素）。
    pub(crate) y: f32,
}

/// 缓存的预览内容。
struct Context {
    /// 选中处的路径和行号。
    at: (PathBuf, usize),
    /// 整个文件的行数；还没有读到内容时为 0。
    total: usize,
    /// 已取出的窗口：首行的行号和取了多少行。
    first: usize,
    taken: usize,
    lines: Vec<String>,
    tokens: Vec<Vec<Token>>,
    /// 取窗口时预览区放得下的行数与行高（逻辑像素）。
    view: (usize, f32),
    document: Option<(DocumentId, u64, &'static str, u64)>,
    /// 未打开文件的整份文本与着色器；打开着的文件直接读文档。
    file: Option<FileText>,
    /// 文件读不到（不存在、没有权限或是二进制）。
    failed: bool,
    /// 所用的词法规则均已就绪。
    settled: bool,
    pending: Option<mpsc::Receiver<Loaded>>,
}

/// 未打开文件的文本与着色器。
struct FileText {
    text: Content,
    highlighter: Highlighter,
}

impl Preview {
    /// 返回已经读到的内容，还在后台读取、读取失败时返回 `None`。
    pub(crate) fn lines(&self) -> Option<PreviewLines<'_>> {
        let c = self.context.as_ref().filter(|c| !c.lines.is_empty())?;
        Some(PreviewLines {
            at: c.at.1,
            first: c.first,
            lines: &c.lines,
            tokens: &c.tokens,
            total: c.total,
            y: self.y.unwrap_or(c.centered_y()),
        })
    }

    /// 丢弃已读到的内容，下次加载时重新读取。
    pub(super) fn forget(&mut self) {
        self.context = None;
    }

    /// 是否在等后台读取的结果。
    pub(in crate::app) fn is_loading(&self) -> bool {
        self.context.as_ref().is_some_and(|c| c.pending.is_some())
    }
}

impl Context {
    /// 让选中的一行居中时的纵向滚动量（逻辑像素）。
    fn centered_y(&self) -> f32 {
        let (count, line_h) = self.view;
        let rows = count.max(1);
        let first = self
            .at
            .1
            .saturating_sub(rows / 2)
            .min(self.total.saturating_sub(rows));
        first as f32 * line_h
    }
}

impl App {
    /// 让 `preview` 显示 `at`（路径和从 0 起的行号）处此刻可见的 `count` 行（行高 `line_h`，逻辑
    /// 像素），内容没有变化时沿用缓存。
    ///
    /// 路径为空的位置在文档 `untitled` 中。远端的文件和较大的文件在后台读取，读好后重新绘制。
    pub(in crate::app) fn load_preview(
        &mut self,
        preview: &mut Preview,
        at: (PathBuf, usize),
        untitled: Option<DocumentId>,
        (count, line_h): (usize, f32),
    ) {
        let index = if at.0.as_os_str().is_empty() {
            untitled.and_then(|id| self.editor.index_of(id))
        } else {
            self.result_document_index(&at.0)
        };
        let document = index
            .and_then(|index| self.editor.documents.get(index))
            .map(|doc| {
                (
                    doc.id,
                    doc.revision,
                    doc.highlighter.language().id,
                    doc.highlighter.syntax_revision(),
                )
            });

        // 换了选中处，或文档变了版本：滚动位置回到匹配处居中，重新读取。
        if preview
            .context
            .as_ref()
            .is_none_or(|c| c.at != at || c.document != document)
        {
            preview.x = None;
            preview.y = None;
            preview.context = Some(Context {
                at: at.clone(),
                total: 0,
                first: 0,
                taken: 0,
                lines: Vec::new(),
                tokens: Vec::new(),
                view: (count, line_h),
                document,
                file: None,
                failed: false,
                settled: true,
                pending: None,
            });
        }
        let Some(c) = preview.context.as_mut() else {
            return;
        };
        c.view = (count, line_h);

        // 后台读取的结果。
        if let Some(job) = c.pending.as_ref() {
            match job.try_recv() {
                Ok(loaded) => {
                    c.pending = None;
                    c.file = loaded.map(|(text, language)| FileText {
                        text,
                        highlighter: Highlighter::new(language),
                    });
                    c.failed = c.file.is_none();
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    c.pending = None;
                    c.failed = true;
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }

        // 打开着的文件直接读文档，不保留缓存的副本。
        if document.is_some() {
            c.file = None;
            c.failed = false;
        } else if c.file.is_none() && !c.failed && !at.0.as_os_str().is_empty() {
            // 远端的文件和较大的文件在后台读取，其余的当场读取。
            if winc_backend::is_remote(&at.0)
                || winc_backend::fs::metadata(&at.0).is_ok_and(|m| m.len > 512 << 10)
            {
                let (send, receive) = mpsc::channel();
                c.pending = Some(receive);
                let path = at.0.clone();
                let proxy = self.link.proxy.clone();
                winc_editor::background::spawn(move || {
                    if send.send(Document::read_search_source(&path).ok()).is_ok()
                        && let Some(proxy) = proxy
                    {
                        let _ = proxy.send_event(UserEvent::Searched);
                    }
                });
                return;
            }
            c.file = Document::read_search_source(&at.0)
                .ok()
                .map(|(text, language)| FileText {
                    text,
                    highlighter: Highlighter::new(language),
                });
            c.failed = c.file.is_none();
        }

        // 取可见的窗口。
        let open = index.and_then(|index| self.editor.documents.get_mut(index));
        let total = match (&open, &c.file) {
            (Some(doc), _) => effective_total(doc.text()),
            (None, Some(file)) => effective_total(&file.text),
            (None, None) => 0,
        };
        let want = window_first(preview.y, at.1, (count, line_h), total);
        let taken = count.saturating_add(WINDOW_EXTRA);
        if c.first != want || c.taken != taken || c.total != total || !c.settled {
            let (lines, tokens, settled) = match (open, c.file.as_mut()) {
                (Some(doc), _) => read_document(doc, want, taken, total),
                (None, Some(file)) => read_file(file, want, taken, total),
                (None, None) => (Vec::new(), Vec::new(), true),
            };
            (c.first, c.taken, c.total) = (want, taken, total);
            (c.lines, c.tokens, c.settled) = (lines, tokens, settled);
        }
        self.caches.highlight_pending |= !c.settled;
    }
}

/// 取窗口的首行行号：有纵向滚动量 `y` 时按它对齐，否则让第 `at` 行在可见的 `count` 行里居中。
fn window_first(y: Option<f32>, at: usize, (count, line_h): (usize, f32), total: usize) -> usize {
    let rows = count.max(1);
    let first = match y {
        Some(y) if line_h > 0.0 => (y / line_h).floor().max(0.0) as usize,
        _ => at.saturating_sub(rows / 2),
    };
    first.min(total.saturating_sub(rows))
}

/// 预览可以滚动的行数：文件以换行结尾时最后那个空行不计。
fn effective_total(text: &impl Lines) -> usize {
    let total = text.line_count();
    let empty_last = total > 0 && text.line_prefix(total - 1, 1).slice().len_chars() == 0;
    total.saturating_sub(usize::from(empty_last))
}

/// 从打开的文档中读取第 `first` 行起的 `count` 行（不超过 `total` 行）的文字与着色范围。
fn read_document(
    doc: &mut Document,
    first: usize,
    count: usize,
    total: usize,
) -> (Vec<String>, Vec<Vec<Token>>, bool) {
    let end = (first + count).min(total);
    let settled = first >= end || doc.prepare_highlight(end - 1);
    let (lines, tokens) = (first..end)
        .map(|line| {
            let source = doc
                .text()
                .line_prefix(line, winc_core::text::MAX_LINE_BYTES);
            let source = source.slice().to_string();
            let mut tokens = Vec::new();
            doc.highlight_tokens(line, &mut tokens);
            (source, tokens)
        })
        .unzip();
    (lines, tokens, settled)
}

/// 从缓存的文件文本中读取第 `first` 行起的 `count` 行（不超过 `total` 行）的文字与着色范围。
fn read_file(
    file: &mut FileText,
    first: usize,
    count: usize,
    total: usize,
) -> (Vec<String>, Vec<Vec<Token>>, bool) {
    let end = (first + count).min(total);
    let settled = first >= end || file.highlighter.prepare(&file.text, end - 1);
    let (lines, tokens) = (first..end)
        .map(|line| {
            let source = file.text.line_prefix(line, winc_core::text::MAX_LINE_BYTES);
            let source = source.slice().to_string();
            let mut tokens = Vec::new();
            file.highlighter.tokens(&file.text, line, &mut tokens);
            (source, tokens)
        })
        .unzip();
    (lines, tokens, settled)
}
