//! Small building blocks shared by every page, in the same shape as LTF
//! MediaBox's `ui::widgets` (card/setting/field/switch/stack), so both apps
//! share one visual language even though this icon set is local.

use windows_reactor::*;

/// Opacity of secondary text, matching the Fluent secondary text ramp.
const DIM: f64 = 0.72;

pub fn dim(text: impl Into<String>) -> View {
    TextBlock::new()
        .text(text)
        .font_size(13.0)
        .opacity(DIM)
        .text_wrapping(TextWrapping::Wrap)
        .into()
}

/// Single line of text, vertically centred in its row.
pub fn middle(text: impl Into<String>) -> TextBlock {
    TextBlock::new()
        .text(text)
        .max_lines(1)
        .text_trimming(TextTrimming::CharacterEllipsis)
        .vertical_alignment(VerticalAlignment::Center)
}

pub fn middle_dim(text: impl Into<String>) -> TextBlock {
    middle(text).font_size(13.0).opacity(DIM)
}

pub fn section(text: impl Into<String>) -> View {
    TextBlock::new()
        .text(text)
        .font_size(20.0)
        .font_weight(FontWeight::SEMI_BOLD)
        .margin(Thickness::new(0.0, 8.0, 0.0, 0.0))
        .into()
}

pub fn strong(text: impl Into<String>) -> TextBlock {
    TextBlock::new().text(text).font_weight(FontWeight::SEMI_BOLD)
}

/// Page title with the page's current activity on the same line.
pub fn page_header(title: &str, status: &str) -> View {
    Grid::new()
        .columns([GridLength::Auto, GridLength::STAR])
        .column_spacing(20.0)
        .children((
            TextBlock::new()
                .grid_column(0)
                .text(title)
                .font_size(28.0)
                .font_weight(FontWeight::SEMI_BOLD),
            TextBlock::new()
                .grid_column(1)
                .text(status)
                .font_size(13.0)
                .opacity(DIM)
                .text_wrapping(TextWrapping::Wrap)
                .max_lines(2)
                .text_trimming(TextTrimming::CharacterEllipsis)
                .horizontal_alignment(HorizontalAlignment::Right)
                .vertical_alignment(VerticalAlignment::Center),
        ))
}

pub fn cell(column: i32, content: impl Into<View>) -> View {
    Border::new()
        .grid_column(column)
        .vertical_alignment(VerticalAlignment::Center)
        .content(content)
}

fn surface(padding: Thickness, content: View) -> View {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(8.0)
        .padding(padding)
        .content(content)
}

pub fn card(content: View) -> View {
    surface(Thickness::xy(20.0, 16.0), content)
}

pub fn stack_spaced(spacing: f64, items: Vec<View>) -> View {
    StackPanel::new().spacing(spacing).keyed_children(
        items
            .into_iter()
            .enumerate()
            .map(|(index, item)| KeyedView::new(index as u64, item)),
    )
}

pub fn stack(items: Vec<View>) -> View {
    stack_spaced(10.0, items)
}

pub fn horizontal(spacing: f64, items: Vec<View>) -> View {
    StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(spacing)
        .keyed_children(
            items
                .into_iter()
                .enumerate()
                .map(|(index, item)| KeyedView::new(index as u64, item)),
        )
}

/// Leading content that fills the row and actions kept at its right edge.
pub fn split_row(left: View, right: View) -> View {
    Grid::new()
        .columns([GridLength::STAR, GridLength::Auto])
        .column_spacing(12.0)
        .children((cell(0, left), cell(1, right)))
}

pub fn setting_row(name: View, control: View) -> View {
    card(Border::new().min_height(44.0).content(split_row(name, control)))
}

/// Windows settings style row: description on the left, control on the right.
pub fn setting(title: &str, description: &str, control: impl Into<View>) -> View {
    let mut text: Vec<View> = vec![TextBlock::new().text(title).into()];
    if !description.is_empty() {
        text.push(dim(description));
    }
    setting_row(stack_spaced(2.0, text), control.into())
}

pub fn switch(name: &str, value: bool, callback: Callback<bool>) -> View {
    ToggleSwitch::new()
        .automation_name(name)
        .min_width(0.0)
        .is_on(value)
        .on_toggled(callback)
        .into()
}

/// Labelled text field, full width inside its parent.
pub fn text_field(name: &str, placeholder: &str, value: &str, changed: Callback<String>) -> View {
    TextBox::new()
        .automation_name(name)
        .placeholder_text(placeholder)
        .text(value)
        .on_text_changed(changed)
        .into()
}

/// A fixed-size icon drawn from raw WinUI path-geometry data.
pub fn icon(path_data: impl Into<String>, size: f64) -> View {
    Viewbox::new()
        .width(size)
        .height(size)
        .vertical_alignment(VerticalAlignment::Center)
        .slots([SlotView::new(
            ViewboxSlot::Child,
            PathIcon::new().data(path_data),
        )])
}
