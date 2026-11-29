use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use crate::app::{App, Operation, REMOVE_MODES};
use crate::model::format_bytes;
use crate::ui;

fn overlay_rect(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width.saturating_sub(4)).max(20);
    let height = height.min(area.height.saturating_sub(2)).max(5);
    Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    }
}

fn modal_block(title: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default())
        .title(Line::from(Span::styled(
            format!(" {title} "),
            Style::default().add_modifier(Modifier::BOLD),
        )))
        .title_alignment(Alignment::Left)
}

pub fn draw_confirm(frame: &mut Frame, app: &App, area: Rect) {
    let Some(dialog) = &app.confirm else {
        return;
    };
    let width = area.width.saturating_sub(8).clamp(40, 108).min(area.width);
    let text_width = width.saturating_sub(6) as usize;
    let mut body: Vec<Line<'static>> = Vec::new();
    body.push(Line::from(Span::styled(
        dialog.title.clone(),
        Style::default().add_modifier(Modifier::BOLD),
    )));
    body.push(Line::from(""));
    if dialog.danger {
        push_wrapped(
            &mut body,
            "THIS OPERATION IS DANGEROUS AND CAN BREAK THE SYSTEM",
            text_width,
            " ⚠ ",
            "   ",
            Style::default().add_modifier(Modifier::BOLD),
        );
        body.push(Line::from(""));
    }
    for item in &dialog.summary {
        push_wrapped(&mut body, item, text_width, " • ", "   ", Style::default());
    }
    if !dialog.commands.is_empty() {
        body.push(Line::from(""));
        body.push(Line::from(Span::styled(
            "COMMANDS",
            Style::default().add_modifier(Modifier::BOLD),
        )));
        for command in &dialog.commands {
            push_wrapped(
                &mut body,
                command,
                text_width,
                " $ ",
                "   ",
                Style::default(),
            );
        }
    }
    body.push(Line::from(""));

    let max_height = area.height.saturating_sub(2).max(8);
    let hint_rows = 1u16;
    let visible_rows = max_height.saturating_sub(2 + hint_rows);
    let content = body.len() as u16;
    let height = (content + 2 + hint_rows)
        .clamp(8, max_height)
        .min(area.height);
    let rect = overlay_rect(area, width, height);
    let inner = Rect {
        x: rect.x + 2,
        y: rect.y + 1,
        width: rect.width.saturating_sub(4),
        height: rect.height.saturating_sub(2),
    };
    let visible = visible_rows.min(content).max(1) as usize;
    let scroll = dialog
        .scroll
        .min(content.saturating_sub(visible as u16) as usize);
    let title = if content > visible_rows {
        format!(
            "CONFIRM · {}-{} of {}",
            scroll + 1,
            (scroll + visible).min(content as usize),
            content
        )
    } else {
        "CONFIRM".to_string()
    };

    frame.render_widget(Clear, rect);
    frame.render_widget(modal_block(&title), rect);
    frame.render_widget(
        Paragraph::new(
            body.into_iter()
                .skip(scroll)
                .take(visible)
                .collect::<Vec<_>>(),
        ),
        Rect {
            height: inner.height.saturating_sub(hint_rows),
            ..inner
        },
    );

    let mut hints = vec![
        Span::styled("[Enter] run", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled("   ", Style::default()),
        Span::styled(
            "[Esc] cancel",
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ];
    if content > visible_rows {
        hints.push(Span::styled("   ", Style::default()));
        hints.push(Span::styled(
            "[↑↓] scroll",
            Style::default().add_modifier(Modifier::BOLD),
        ));
    }
    if dialog.needs_sudo {
        hints.push(Span::styled(
            "   sudo password requested",
            Style::default().add_modifier(Modifier::DIM),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(hints)),
        Rect {
            y: inner.y + inner.height.saturating_sub(hint_rows),
            height: hint_rows,
            ..inner
        },
    );
}

pub fn draw_password(frame: &mut Frame, app: &App, area: Rect) {
    let Some(prompt) = &app.password else {
        return;
    };
    let width = area.width.saturating_sub(8).clamp(50, 92).min(area.width);
    let text_width = width.saturating_sub(6) as usize;
    let mut body: Vec<Line<'static>> = Vec::new();
    body.push(Line::from(Span::styled(
        prompt.title.clone(),
        Style::default().add_modifier(Modifier::BOLD),
    )));
    body.push(Line::from(""));
    push_wrapped(
        &mut body,
        "PPM needs administrator rights for this operation. Enter your account password: it is handed to sudo once and never stored or written to the log.",
        text_width,
        " ",
        " ",
        Style::default(),
    );
    body.push(Line::from(""));
    if prompt.busy {
        body.push(Line::from(vec![
            Span::styled(" Password  ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(
                "••••••  authenticating…",
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]));
    } else {
        let masked = "•".repeat(prompt.input.chars().count());
        body.push(Line::from(vec![
            Span::styled(" Password  ", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(masked, Style::default().add_modifier(Modifier::BOLD)),
            Span::styled("▏", Style::default().add_modifier(Modifier::BOLD)),
        ]));
    }
    if let Some(error) = &prompt.error {
        body.push(Line::from(""));
        push_wrapped(
            &mut body,
            &format!("! {error}"),
            text_width,
            " ",
            " ",
            Style::default().add_modifier(Modifier::BOLD),
        );
    }
    if prompt.attempts > 0 {
        body.push(Line::from(Span::styled(
            format!(" attempt {} of 3", prompt.attempts.min(3)),
            Style::default().add_modifier(Modifier::DIM),
        )));
    }
    body.push(Line::from(""));
    body.push(Line::from(vec![
        Span::styled(
            "[Enter] authenticate",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled("   ", Style::default()),
        Span::styled(
            "[Esc] cancel operation",
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ]));

    let height = (body.len() as u16 + 2)
        .min(area.height.saturating_sub(2))
        .max(8);
    let rect = overlay_rect(area, width, height);
    let inner = Rect {
        x: rect.x + 2,
        y: rect.y + 1,
        width: rect.width.saturating_sub(4),
        height: rect.height.saturating_sub(2),
    };
    frame.render_widget(Clear, rect);
    frame.render_widget(modal_block("SUDO PASSWORD"), rect);
    frame.render_widget(Paragraph::new(body), inner);
}

pub fn draw_download_picker(frame: &mut Frame, app: &App, area: Rect) {
    let Some(picker) = &app.download_picker else {
        return;
    };
    let width = area.width.saturating_sub(8).clamp(56, 122).min(area.width);
    let height = (picker.indices.len() as u16 + 4)
        .clamp(12, (area.height * 85 / 100).max(12))
        .min(area.height.saturating_sub(2));
    let rect = overlay_rect(area, width, height);
    let title = format!(
        "DOWNLOAD · {} selected · {} shown",
        picker.checked.len(),
        ui::thousands(picker.indices.len())
    );
    frame.render_widget(Clear, rect);
    frame.render_widget(modal_block(&title), rect);
    let inner = Rect {
        x: rect.x + 2,
        y: rect.y + 1,
        width: rect.width.saturating_sub(4),
        height: rect.height.saturating_sub(2),
    };
    if inner.height < 5 {
        return;
    }
    let list_height = inner.height.saturating_sub(2) as usize;
    let mut offset = picker.offset;
    if picker.selected < offset {
        offset = picker.selected;
    }
    if picker.selected >= offset + list_height {
        offset = picker.selected + 1 - list_height;
    }

    let header = Line::from(vec![
        Span::styled("    ", Style::default()),
        Span::styled(
            format!(
                "{:<width$}",
                "PACKAGE",
                width = inner.width.saturating_sub(30) as usize
            ),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled("  VERSION", Style::default().add_modifier(Modifier::BOLD)),
    ]);
    frame.render_widget(Paragraph::new(header), Rect { height: 1, ..inner });

    let mut lines: Vec<Line> = Vec::new();
    for slot in 0..list_height {
        let position = offset + slot;
        let Some(index) = picker.indices.get(position).copied() else {
            break;
        };
        let Some(row) = app.browse.rows.get(index) else {
            continue;
        };
        let checked = picker.checked.contains(&row.name);
        let selected = position == picker.selected;
        let cursor = if selected { "▸" } else { " " };
        let mark = if checked { "[x]" } else { "[ ]" };
        let name_width = inner.width.saturating_sub(30) as usize;
        let name: String = if row.name.chars().count() > name_width {
            let mut truncated: String = row
                .name
                .chars()
                .take(name_width.saturating_sub(1))
                .collect();
            truncated.push('…');
            truncated
        } else {
            row.name.clone()
        };
        let version = app.row_display_version(row);
        let mut line = Line::from(vec![
            Span::styled(
                format!(" {cursor} {mark} "),
                if selected {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                },
            ),
            Span::styled(
                format!("{name:<name_width$}"),
                if selected {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                },
            ),
            ui::source_tag(row.source),
            Span::styled(
                format!(" {version:<14}"),
                if selected {
                    Style::default()
                } else {
                    Style::default().add_modifier(Modifier::DIM)
                },
            ),
        ]);
        if selected {
            line = line.style(Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED));
        }
        lines.push(line);
    }

    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            y: inner.y + 1,
            height: list_height as u16,
            ..inner
        },
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                " [Space] select/unselect",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled("   ", Style::default()),
            Span::styled("[a] all", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled("   ", Style::default()),
            Span::styled("[c] clear", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled("   ", Style::default()),
            Span::styled(
                "[Enter] download",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled("   ", Style::default()),
            Span::styled(
                "[Esc] cancel",
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ])),
        Rect {
            y: inner.y + inner.height - 1,
            height: 1,
            ..inner
        },
    );
}

pub fn draw_remove_picker(frame: &mut Frame, app: &App, area: Rect) {
    let Some(selected) = app.remove_picker else {
        return;
    };
    let width = area.width.saturating_sub(8).min(100);
    let height = (REMOVE_MODES.len() as u16 + 11).min(area.height.saturating_sub(2));
    let rect = overlay_rect(area, width, height);
    frame.render_widget(Clear, rect);
    frame.render_widget(modal_block("REMOVE PACKAGES · REMOVAL MODE"), rect);
    let inner = Rect {
        x: rect.x + 2,
        y: rect.y + 1,
        width: rect.width.saturating_sub(4),
        height: rect.height.saturating_sub(2),
    };
    if inner.height < 5 {
        return;
    }

    let text_width = inner.width as usize;
    let flag_width = 5;
    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(Span::styled(
        "Choose how pacman should remove the selected package(s):",
        Style::default().add_modifier(Modifier::DIM),
    )));
    lines.push(Line::from(""));

    for (index, mode) in REMOVE_MODES.iter().enumerate() {
        let is_selected = index == selected;
        let marker = if is_selected { "▸" } else { " " };
        let number = format!("{})", index + 1);
        let prefix = format!(" {marker} {number} ");
        let flag = format!("-{}", mode.flag());
        let danger = if mode.is_dangerous() {
            " (dangerous)"
        } else {
            ""
        };
        let danger_width = 12;
        let fixed = prefix.chars().count() + 1 + flag_width + danger_width;
        let title_width = text_width.saturating_sub(fixed).max(10);
        let title = truncate(mode.title(), title_width);
        let mut line = Line::from(vec![
            Span::styled(prefix, Style::default()),
            Span::styled(
                format!("{title:<title_width$}"),
                if is_selected {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                },
            ),
            Span::styled(" ", Style::default()),
            Span::styled(format!("{flag:>flag_width$}"), Style::default()),
            Span::styled(
                danger.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]);
        if is_selected {
            line = line.style(Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED));
        }
        lines.push(line);
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Removal needs administrator rights: PPM will ask for your sudo password before running pacman.",
        Style::default().add_modifier(Modifier::DIM),
    )));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(" [1-7]", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(
            " quick pick   ",
            Style::default().add_modifier(Modifier::DIM),
        ),
        Span::styled("[↑↓]", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" choose   ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled("[Enter]", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" remove   ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled("[Esc]", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" cancel", Style::default().add_modifier(Modifier::DIM)),
    ]));

    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::default())
            .wrap(Wrap { trim: false }),
        inner,
    );
}

pub fn draw_operation(frame: &mut Frame, app: &App, area: Rect) {
    let Some(operation) = &app.overlay else {
        return;
    };
    let rect = overlay_rect(
        area,
        area.width.saturating_sub(10).min(100),
        (area.height * 72 / 100).max(10),
    );
    frame.render_widget(Clear, rect);
    let title = truncate(&operation.title, rect.width.saturating_sub(14) as usize);
    frame.render_widget(modal_block(&format!("OPERATION · {title}")), rect);

    let inner = Rect {
        x: rect.x + 2,
        y: rect.y + 1,
        width: rect.width.saturating_sub(4),
        height: rect.height.saturating_sub(2),
    };
    if inner.height < 3 {
        return;
    }

    let has_progress = operation.progress.is_some();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(if has_progress { 1 } else { 0 }),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(inner);

    draw_operation_status(frame, operation, chunks[0], app.spinner);
    if let Some(progress) = &operation.progress {
        draw_progress(frame, progress, chunks[1]);
    }
    draw_operation_log(frame, operation, chunks[2]);
    draw_operation_hints(frame, operation, chunks[3]);
}

fn draw_operation_status(frame: &mut Frame, operation: &Operation, area: Rect, spinner: u64) {
    let elapsed = operation.started.elapsed();
    let (icon, text) = if operation.running {
        let mut text = format!("{} · {}", operation.status, format_elapsed(elapsed));
        if elapsed >= std::time::Duration::from_secs(12) {
            text.push_str(" · still working…");
        }
        (ui::SPINNER[(spinner as usize) % ui::SPINNER.len()], text)
    } else {
        match operation.result {
            Some(true) => (
                "✓",
                format!("done — {} · {}", operation.status, format_elapsed(elapsed)),
            ),
            Some(false) => ("×", operation.status.clone()),
            None => ("·", operation.status.clone()),
        }
    };
    let line = Line::from(vec![
        Span::styled(format!(" {icon} "), Style::default()),
        Span::styled(text, Style::default().add_modifier(Modifier::BOLD)),
    ]);
    frame.render_widget(Paragraph::new(line).style(Style::default()), area);
}

fn format_elapsed(elapsed: std::time::Duration) -> String {
    let total = elapsed.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn progress_label(progress: &crate::event::Progress) -> String {
    let percent = (progress.fraction() * 100.0).round() as u64;
    let speed = progress
        .speed_bps
        .map(|bps| format!("  ·  {}/s", format_bytes(bps.max(0.0) as u64)))
        .unwrap_or_default();
    let total = progress
        .total
        .map(|total| format!(" / {}", format_bytes(total)))
        .unwrap_or_default();
    format!(
        " {percent:>3}%  {}{total}{speed}  ·  {}  ({}/{}) ",
        format_bytes(progress.done),
        truncate(&progress.file, 36),
        progress.files_done + 1,
        progress.files_total
    )
}

fn draw_progress(frame: &mut Frame, progress: &crate::event::Progress, area: Rect) {
    if area.width == 0 {
        return;
    }
    let width = area.width as usize;
    let bar_width = 20.min(width.saturating_sub(10)).max(1);
    let filled = ((progress.fraction() * bar_width as f64).round() as usize).min(bar_width);
    let mut cells = vec![' '; bar_width];
    for cell in cells.iter_mut().take(filled) {
        *cell = '=';
    }
    if filled > 0 && filled < bar_width {
        cells[filled] = '>';
    }
    let bar: String = cells.into_iter().collect();
    let mut text = format!(" [{bar}] {}", progress_label(progress).trim());
    if text.chars().count() > width {
        text = text.chars().take(width).collect();
    }
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            text,
            Style::default().add_modifier(Modifier::BOLD),
        ))),
        area,
    );
}

fn draw_operation_log(frame: &mut Frame, operation: &Operation, area: Rect) {
    let visible = area.height as usize;
    let start = operation.lines.len().saturating_sub(visible);
    let width = area.width as usize;
    let lines: Vec<Line> = operation.lines[start..]
        .iter()
        .map(|(text, error)| {
            let style = if *error {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            Line::from(Span::styled(
                format!(
                    " {:<width$}",
                    truncate(text, width.saturating_sub(1)),
                    width = width.saturating_sub(1)
                ),
                style,
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).style(Style::default()), area);
}

fn draw_operation_hints(frame: &mut Frame, operation: &Operation, area: Rect) {
    let hints: Vec<Span> = if operation.running {
        vec![
            Span::styled(" [Esc]", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" cancel everything", Style::default()),
        ]
    } else {
        vec![
            Span::styled(" [Enter]", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" close", Style::default()),
        ]
    };
    frame.render_widget(
        Paragraph::new(Line::from(hints))
            .style(Style::default())
            .alignment(Alignment::Right),
        area,
    );
}

pub fn draw_help(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines: Vec<Line> = Vec::new();
    let section = |title: &'static str, lines: &mut Vec<Line<'static>>| {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            title,
            Style::default().add_modifier(Modifier::BOLD),
        )));
    };

    lines.push(Line::from(Span::styled(
        "PPM · Powerful Package Manager",
        Style::default().add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        "Every pacman repository and the AUR in one flat searchable list.",
        Style::default(),
    )));

    section("GLOBAL", &mut lines);
    for (key, description) in [
        ("↑ ↓ / j k", "move the selection"),
        ("Enter", "select / confirm"),
        ("Esc", "step back (clears the search first)"),
        ("F1 or ?", "show this help"),
        ("Ctrl+C", "quit PPM"),
    ] {
        lines.push(help_line(key, description));
    }

    section("PACKAGE BROWSER", &mut lines);
    for (key, description) in [
        ("type", "filter the flat package list"),
        ("Backspace", "delete a character"),
        ("Ctrl+U", "clear the search field"),
        ("Tab", "mark the package and move down (quick multi-select)"),
        ("Shift+Tab", "mark the package and move up"),
        ("Space", "toggle the mark without moving the cursor"),
        ("Ctrl+D", "open the download picker for the marked packages"),
        ("Enter", "install / remove / upgrade / reinstall"),
        ("Ctrl+R", "reload package data"),
    ] {
        lines.push(help_line(key, description));
    }

    section("NOTES", &mut lines);
    for (label, description) in [
        (
            "downloads",
            "package tarballs and AUR snapshots are saved to the downloads directory",
        ),
        (
            "sudo",
            "system changes (install/remove/update/downgrade/clean) ask for your sudo password in a secure prompt; the password is used once and never stored or logged; read-only queries and downloads need no root",
        ),
        (
            "AUR",
            "AUR packages are built and installed with yay or paru; PPM asks for the sudo password before the helper starts",
        ),
        (
            "remove modes",
            "on the Remove screen Enter opens a picker: -R, -Rn, -Rns, -Rnc, -Rs, -Rdd, -Rddn; force modes are marked dangerous",
        ),
        (
            "locked database",
            "when pacman reports db.lck, or yay/paru wait for it forever, PPM stops the waiting command, offers to remove /var/lib/pacman/db.lck and retries after you confirm that no other package manager is running",
        ),
        (
            "flat list",
            "repositories are merged on purpose: only per-package metadata mentions the AUR",
        ),
    ] {
        lines.push(help_line(label, description));
    }

    let width = area.width.saturating_sub(10).min(104);
    let height = (area.height * 90 / 100)
        .max(lines.len() as u16 + 2)
        .min(area.height.saturating_sub(2));
    let rect = overlay_rect(area, width, height);
    frame.render_widget(Clear, rect);
    frame.render_widget(modal_block("HELP"), rect);
    let inner = Rect {
        x: rect.x + 2,
        y: rect.y + 1,
        width: rect.width.saturating_sub(4),
        height: rect.height.saturating_sub(2),
    };
    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::default())
            .wrap(Wrap { trim: false }),
        inner,
    );
    let _ = app;
}

fn help_line(key: &str, description: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!(" {key:<12} "), Style::default()),
        Span::styled(description.to_string(), Style::default()),
    ])
}

fn push_wrapped(
    body: &mut Vec<Line<'static>>,
    text: &str,
    width: usize,
    first_prefix: &str,
    rest_prefix: &str,
    style: Style,
) {
    let prefix_width = first_prefix
        .chars()
        .count()
        .max(rest_prefix.chars().count());
    let usable = width.saturating_sub(prefix_width).max(8);
    for (index, part) in wrap_line(text, usable).iter().enumerate() {
        let prefix = if index == 0 {
            first_prefix
        } else {
            rest_prefix
        };
        body.push(Line::from(Span::styled(format!("{prefix}{part}"), style)));
    }
}

fn wrap_line(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    if text.is_empty() {
        return vec![String::new()];
    }
    if text.chars().count() <= width {
        return vec![text.to_string()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_len = 0usize;
    for word in text.split(' ') {
        let word_len = word.chars().count();
        if current_len > 0 && current_len + 1 + word_len > width {
            lines.push(std::mem::take(&mut current));
            current_len = 0;
        }
        if word_len > width {
            if current_len > 0 {
                lines.push(std::mem::take(&mut current));
                current_len = 0;
            }
            let mut chunk = String::new();
            let mut chunk_len = 0usize;
            for character in word.chars() {
                chunk.push(character);
                chunk_len += 1;
                if chunk_len == width {
                    lines.push(std::mem::take(&mut chunk));
                    chunk_len = 0;
                }
            }
            if !chunk.is_empty() {
                current_len = chunk_len;
                current = chunk;
            }
            continue;
        }
        if current_len > 0 {
            current.push(' ');
            current_len += 1;
        }
        current.push_str(word);
        current_len += word_len;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_text_at_word_boundaries() {
        let lines = wrap_line("one two three four five", 9);
        assert_eq!(lines, ["one two", "three", "four five"]);
    }

    #[test]
    fn wraps_long_words_and_keeps_every_character() {
        let text = "abcdefghijklmnopqrstuvwxyz";
        let lines = wrap_line(text, 8);
        assert_eq!(lines, ["abcdefgh", "ijklmnop", "qrstuvwx", "yz"]);
        assert_eq!(lines.concat(), text);
    }

    #[test]
    fn leaves_short_text_on_one_line() {
        assert_eq!(wrap_line("short", 20), ["short"]);
        assert_eq!(wrap_line("", 20), [""]);
    }

    #[test]
    fn confirm_dialog_fits_and_scrolls_in_a_small_terminal() {
        use crate::app::{App, ConfirmDialog, PendingAction};
        use crate::repo::Paths;
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use std::path::PathBuf;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(
            tx,
            Paths {
                cache_dir: PathBuf::from("/tmp/ppm-cache"),
                downloads_dir: PathBuf::from("/tmp/ppm-downloads"),
            },
            reqwest::Client::new(),
        );
        let summary: Vec<String> = (0..80)
            .map(|index| {
                format!("package-{index}: a fairly long description that must wrap in the dialog")
            })
            .collect();
        let command = format!("sudo pacman -S --needed --noconfirm {}", "pkg ".repeat(60));
        app.confirm = Some(ConfirmDialog {
            title: "Install 80 package(s)".to_string(),
            summary,
            commands: vec![command],
            action: PendingAction::CleanCache,
            danger: true,
            needs_sudo: true,
            scroll: 0,
        });

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| crate::ui::draw(frame, &mut app))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        assert!(text.contains("CONFIRM"));
        assert!(text.contains("[Enter] run"));
        assert!(text.contains("[Esc] cancel"));
        assert!(text.contains("DANGEROUS"));
        assert!(
            text.contains(" of "),
            "overflowing dialog must show a scroll range"
        );
        assert!(text.contains("sudo password requested"));
    }
}
