//! The screen: four small cards, the movement, its frequencies and the
//! bumps.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{self, Canvas, Circle};
use ratatui::widgets::{Axis, Block, BorderType, Chart, Dataset, GraphType, Paragraph, Sparkline};
use ratatui::Frame;

use crate::clock;
use crate::feed::State;
use crate::light::{self, Light};
use crate::motion::{Bump, Motion, Movement};

/// From this width on, four cards fit side by side.
const WIDE: u16 = 76;

const AXES: [(&str, Color); 3] = [
    ("X", Color::Yellow),
    ("Y", Color::Cyan),
    ("Z", Color::Magenta),
];

/// What there is to show.
#[derive(Debug)]
pub struct Scene<'a> {
    /// How it goes with the samples.
    pub state: &'a State,
    /// How often they came back.
    pub reconnects: u32,
    /// What the motion sensors say.
    pub motion: &'a Motion,
    /// What the light sensor says.
    pub light: &'a Light,
    /// The lid's angle in degrees, once known.
    pub lid: Option<f32>,
}

/// A part of the screen.
#[derive(Clone, Copy)]
enum Part {
    Level,
    Lid,
    Light,
    Turning,
    Movement,
    Frequencies,
    Bumps,
}

/// Parts side by side, the rows they need, and whether more is of use.
type Row = (&'static [Part], u16, bool);

const WIDE_ROWS: &[Row] = &[
    (
        &[Part::Level, Part::Lid, Part::Light, Part::Turning],
        8,
        false,
    ),
    (&[Part::Movement], 7, true),
    (&[Part::Frequencies, Part::Bumps], 7, true),
];

const NARROW_ROWS: &[Row] = &[
    (&[Part::Level, Part::Lid], 8, false),
    (&[Part::Light, Part::Turning], 8, false),
    (&[Part::Movement], 7, true),
    (&[Part::Bumps], 5, true),
    (&[Part::Frequencies], 6, true),
];

/// Draws everything there is room for.
pub fn draw(frame: &mut Frame, scene: &Scene) {
    let [top, body, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    frame.render_widget(status(scene), top);

    let all = if body.width >= WIDE {
        WIDE_ROWS
    } else {
        NARROW_ROWS
    };
    let mut room = body.height;
    let rows: Vec<&Row> = all
        .iter()
        .take_while(|(_, needs, _)| {
            let fits = *needs <= room;
            room = room.saturating_sub(*needs);
            fits
        })
        .collect();
    let heights = rows.iter().map(|(_, needs, grows)| match grows {
        true => Constraint::Min(*needs),
        false => Constraint::Length(*needs),
    });
    for ((parts, ..), area) in rows
        .iter()
        .zip(Layout::vertical(heights).split(body).iter())
    {
        let columns = Layout::horizontal(parts.iter().map(|_| Constraint::Fill(1))).split(*area);
        for (part, area) in parts.iter().zip(columns.iter()) {
            part.draw(frame, *area, scene);
        }
    }

    let hint = if rows.len() < all.len() {
        "q quits   a taller window shows more"
    } else {
        "q quits"
    };
    frame.render_widget(hint.dark_gray(), bottom);
}

fn status(scene: &Scene) -> Line<'static> {
    let rate = scene.motion.rate().unwrap_or(0.0);
    let (color, text) = match scene.state {
        State::Live => (Color::Green, format!("live, {rate:.0} samples a second")),
        State::Silent => (Color::Yellow, "spud is there, but sends nothing".to_owned()),
        State::Absent => (Color::Yellow, "waiting for spud: is it running?".to_owned()),
        State::Refused(why) => (Color::Red, format!("cannot read from spud: {why}")),
    };
    let mut line = Line::from(vec![
        " spud-top  ".bold(),
        Span::styled("● ", color),
        text.into(),
    ]);
    if scene.reconnects > 0 {
        line.push_span(format!("   came back: {}", scene.reconnects).dark_gray());
    }
    line
}

impl Part {
    fn draw(self, frame: &mut Frame, area: Rect, scene: &Scene) {
        let title = match self {
            Self::Level => Line::from(" Level "),
            Self::Lid => Line::from(" Lid "),
            Self::Light => Line::from(" Light "),
            Self::Turning => Line::from(" Turning "),
            Self::Movement => {
                let mut title = Line::from(" Movement, 10 s ");
                for (name, color) in AXES {
                    title.push_span(Span::styled(format!("{name} "), color));
                }
                title
            }
            Self::Frequencies => Line::from(" Swings a second "),
            Self::Bumps => Line::from(" Bumps "),
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Color::DarkGray)
            .title(title.style(Color::Reset));
        let inside = block.inner(area);
        frame.render_widget(block, area);
        if inside.is_empty() {
            return;
        }
        match self {
            Self::Level => level(frame, inside, scene.motion),
            Self::Lid => lid(frame, inside, scene.lid),
            Self::Light => brightness(frame, inside, scene.light),
            Self::Turning => turning(frame, inside, scene.motion),
            Self::Movement => movement(frame, inside, scene.motion),
            Self::Frequencies => frequencies(frame, inside, scene.motion),
            Self::Bumps => bumps(frame, inside, scene.motion),
        }
    }
}

fn nothing_yet(frame: &mut Frame, area: Rect) {
    frame.render_widget("nothing yet".dark_gray(), area);
}

/// A drawing area in which a circle is round, `height` high from `bottom`.
fn canvas<F: Fn(&mut canvas::Context)>(
    area: Rect,
    bottom: f64,
    height: f64,
    paint: F,
) -> Canvas<'static, F> {
    // A character is about twice as high as wide.
    let width = height * f64::from(area.width) / (2.0 * f64::from(area.height.max(1)));
    Canvas::default()
        .marker(Marker::Braille)
        .x_bounds([-width / 2.0, width / 2.0])
        .y_bounds([bottom, bottom + height])
        .paint(paint)
}

/// A ball on the keyboard, seen from above: it rolls to the lower side. The
/// rim is at 10 degrees.
fn level(frame: &mut Frame, area: Rect, motion: &Motion) {
    let Some(lean) = motion.lean() else {
        return nothing_yet(frame, area);
    };
    let [drawing, total, axes] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let (x, y) = (lean.x / 10.0, lean.y / 10.0);
    let inward = x.hypot(y).max(1.0);
    let ball = if lean.total < 1.0 {
        Color::Green
    } else {
        Color::Yellow
    };
    let drawing_of_it = canvas(drawing, -1.2, 2.4, move |context| {
        context.draw(&Circle {
            x: 0.0,
            y: 0.0,
            radius: 1.0,
            color: Color::DarkGray,
        });
        context.layer();
        for radius in [0.08, 0.18] {
            context.draw(&Circle {
                x: x / inward,
                y: y / inward,
                radius,
                color: ball,
            });
        }
    });
    frame.render_widget(drawing_of_it, drawing);
    frame.render_widget(
        Line::from(format!("{:.1}° off level", lean.total)).centered(),
        total,
    );
    let text = format!("X {:+.1}° Y {:+.1}°", plain(lean.x), plain(lean.y));
    frame.render_widget(Line::from(text).centered().dark_gray(), axes);
}

/// Rounded to a tenth, without a minus before a zero.
fn plain(number: f64) -> f64 {
    (number * 10.0).round() / 10.0 + 0.0
}

/// The Mac from the side, its keyboard to the right.
fn lid(frame: &mut Frame, area: Rect, angle: Option<f32>) {
    let Some(angle) = angle else {
        return nothing_yet(frame, area);
    };
    let [drawing, text] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
    let (up, along) = f64::from(angle).to_radians().sin_cos();
    let line = |x2, y2, color| canvas::Line {
        x1: 0.0,
        y1: 0.0,
        x2,
        y2,
        color,
    };
    let drawing_of_it = canvas(drawing, -0.1, 1.2, move |context| {
        context.draw(&line(1.0, 0.0, Color::DarkGray));
        context.layer();
        context.draw(&line(along, up, Color::Cyan));
    });
    frame.render_widget(drawing_of_it, drawing);
    let text_of_it = if angle < 1.0 {
        "closed".to_owned()
    } else {
        format!("open at {angle:.0}°")
    };
    frame.render_widget(Line::from(text_of_it).centered(), text);
}

fn brightness(frame: &mut Frame, area: Rect, light: &Light) {
    let Some(lux) = light.lux else {
        return nothing_yet(frame, area);
    };
    let [number, words, past] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(area);
    let digits = if lux < 10.0 { 1 } else { 0 };
    frame.render_widget(
        Line::from(format!("{lux:.digits$} lux")).centered().bold(),
        number,
    );
    frame.render_widget(Line::from(light::like(lux)).centered().dark_gray(), words);
    let columns: Vec<f64> = light
        .past
        .newest_first()
        .take(past.width.into())
        .map(|&lux| f64::from(lux))
        .collect();
    // Not from the smallest value: a steady light should look steady.
    let most = columns.iter().copied().fold(1.0, f64::max) * 1.3;
    bars(frame, past, columns.iter().rev(), most, Color::Yellow);
}

fn turning(frame: &mut Frame, area: Rect, motion: &Motion) {
    let Some(speeds) = motion.turning() else {
        return nothing_yet(frame, area);
    };
    for (i, ((name, color), speed)) in AXES.into_iter().zip(speeds).enumerate() {
        let row = |n: usize| {
            let y = area.y + (2 * i + n) as u16;
            Rect::new(area.x, y, area.width, 1).intersection(area)
        };
        let number = Line::from(vec![
            Span::styled(name, color),
            format!(" {:>+7.1} °/s", plain(speed)).into(),
        ]);
        frame.render_widget(number, row(0));
        frame.render_widget(needle(speed / 360.0, area.width).fg(color), row(1));
    }
}

/// A bar from the middle to the left or right, full at -1 and 1. Small
/// values are drawn larger than they are, to be seen at all.
fn needle(value: f64, width: u16) -> Line<'static> {
    let half = usize::from(width.saturating_sub(1) / 2);
    let filled = (value.abs().min(1.0).sqrt() * half as f64).round() as usize;
    let (empty, full) = (" ".repeat(half - filled), "━".repeat(filled));
    let blank = " ".repeat(half);
    Line::from(if value < 0.0 {
        format!("{empty}{full}┃{blank}")
    } else {
        format!("{blank}┃{full}{empty}")
    })
}

fn movement(frame: &mut Frame, area: Rect, motion: &Motion) {
    let Some(newest) = motion.recent.newest_first().next().map(|m| m.time) else {
        return nothing_yet(frame, area);
    };
    let lines: [Vec<(f64, f64)>; 3] = std::array::from_fn(|axis| {
        let point = |m: &Movement| (m.time - newest, m.axes[axis] * 1000.0);
        motion.recent.newest_first().map(point).collect()
    });
    let most = lines
        .iter()
        .flatten()
        .fold(0.0, |most: f64, (_, y)| most.max(y.abs()));
    let reach = round_up(most.max(2.0));
    let datasets = lines
        .iter()
        .zip(AXES)
        .map(|(line, (_, color))| {
            Dataset::default()
                .marker(Marker::Braille)
                .graph_type(GraphType::Line)
                .style(color)
                .data(line)
        })
        .collect();
    let labels = [
        format!("-{reach} mg"),
        "0".to_owned(),
        format!("{reach} mg"),
    ];
    let chart = Chart::new(datasets)
        .x_axis(Axis::default().bounds([-10.0, 0.0]))
        .y_axis(
            Axis::default()
                .bounds([-reach, reach])
                .labels(labels)
                .style(Color::DarkGray),
        );
    frame.render_widget(chart, area);
}

/// The next of 1, 2, 5, 10, 20, 50...
fn round_up(number: f64) -> f64 {
    let power = 10f64.powf(number.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .find(|step| step * power >= number * 0.999_999);
    step.unwrap_or(10.0) * power
}

fn frequencies(frame: &mut Frame, area: Rect, motion: &Motion) {
    let Some(swings) = motion.frequencies().filter(|swings| !swings.is_empty()) else {
        return nothing_yet(frame, area);
    };
    let [graph, scale] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
    let width = usize::from(area.width);
    let columns: Vec<f64> = (0..width)
        .map(|column| {
            let from = column * swings.len() / width;
            let to = ((column + 1) * swings.len()).div_ceil(width).max(from + 1);
            swings[from..to].iter().copied().fold(0.0, f64::max)
        })
        .collect();
    let most = swings.iter().copied().fold(0.0005, f64::max);
    bars(frame, graph, columns.iter(), most, Color::Green);

    let (strongest, strength) = swings
        .iter()
        .enumerate()
        .fold((0, 0.0), |best, (i, &strength)| {
            if strength > best.1 {
                (i, strength)
            } else {
                best
            }
        });
    // Noise is about the same everywhere.
    let average = swings.iter().sum::<f64>() / swings.len() as f64;
    let says = if strength > 4.0 * average {
        format!("mostly {}", strongest + 1)
    } else {
        String::new()
    };
    frame.render_widget("1".dark_gray(), scale);
    frame.render_widget(Line::from(says).centered(), scale);
    let end = Line::from(swings.len().to_string());
    frame.render_widget(end.right_aligned().dark_gray(), scale);
}

fn bars<'a>(
    frame: &mut Frame,
    area: Rect,
    values: impl Iterator<Item = &'a f64>,
    most: f64,
    color: Color,
) {
    const FULL: f64 = 10_000.0;
    let widget = Sparkline::default()
        .data(values.map(|value| (value / most * FULL) as u64))
        .max(FULL as u64)
        .style(color);
    frame.render_widget(widget, area);
}

fn bumps(frame: &mut Frame, area: Rect, motion: &Motion) {
    let now = motion.bump_now();
    let all = now.iter().chain(motion.bumps.newest_first());
    let lines: Vec<Line> = all.take(area.height.into()).map(bump).collect();
    if lines.is_empty() {
        frame.render_widget("none yet: knock on the table".dark_gray(), area);
    } else {
        frame.render_widget(Paragraph::new(lines), area);
    }
}

fn bump(bump: &Bump) -> Line<'static> {
    let (word, color) = match bump.peak {
        ..0.03 => ("light", Color::Green),
        ..0.2 => ("firm", Color::Yellow),
        _ => ("hard", Color::Red),
    };
    Line::from(vec![
        clock::time_of_day(bump.at).dark_gray(),
        Span::styled(format!("  {word:<5}"), Style::new().fg(color).bold()),
        format!(" {:>5.0} mg  {:.1} s", bump.peak * 1000.0, bump.lasted).into(),
    ])
}
