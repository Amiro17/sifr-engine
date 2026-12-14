//! Node types as data.
//!
//! The core never matches on a closed list of node types. Each type is a
//! [`NodeType`] descriptor in a [`Registry`]: it declares the properties a
//! node may carry (with types, defaults and help text), how it draws, its
//! geometry or glyph layout (which drive morphs), its morph family and its
//! drag handles. Validation, evaluation, drawing, morphing and editing all
//! read the registry, so a new object type is a new descriptor rather than a
//! change to the core.
//!
//! [`Registry::describe`] turns the registry into plain data, so tools and AI
//! agents can discover every type and property from the code itself.
//!
//! Units: positions and sizes in scene units (y up), angles in degrees.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::document::Value;
use crate::draw::{self, DrawFn, MorphFn};
use crate::figures::{self, GeometryFn, LayoutFn};

/// The type of a node property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueType {
    Number,
    /// A vector of the given dimension. A 2D position is `Vector(2)`; a 3D
    /// node type would declare `Vector(3)`.
    Vector(usize),
    /// A list of 2D points as a flat vector `[x1, y1, x2, y2, ...]` (even
    /// length, at least one point). Tweens need the same number of points.
    Points,
    /// A list of numbers `[a, b, c, ...]` (at least one), e.g. a bar
    /// chart's values. Tweens need as many numbers.
    Numbers,
    Text,
    /// One of a fixed set of words, e.g. an arrow's `tips`.
    Choice(Vec<String>),
    /// Plain text drawn with the math font's upright letters (checked for
    /// missing glyphs when validated).
    Label,
    Bool,
    /// A colour string: `#rgb`, `#rrggbb`, `#rrggbbaa` or a basic name.
    Color,
    /// TeX math source (the subset in [`crate::tex`]), checked when the
    /// document is validated.
    Tex,
    /// A table of TeX cells (`&` between cells, `\\` between rows),
    /// checked as a table.
    TexTable,
    /// Source code set in the monospaced face (checked for missing glyphs).
    Code,
    /// The id of another node, e.g. the axes a plot is drawn in. With a type
    /// name, the referenced node must be of that type.
    NodeRef(Option<String>),
    /// An expression with bound variables, e.g. a plot's `fn` with `x`.
    /// It yields a number and is sampled on demand rather than resolved to a
    /// single value per frame.
    Function(Vec<String>),
    /// Like `Function`, but yielding a vector of this length: a curve's
    /// point for each `t`, a parametric surface's for each `u`, `v`.
    VecFunction(Vec<String>, usize),
}

impl ValueType {
    /// Human-readable name, used in error messages.
    pub fn name(&self) -> String {
        match self {
            ValueType::Number => "number".into(),
            ValueType::Vector(n) => format!("vec{n}"),
            ValueType::Points => "points ([x1, y1, x2, y2, ...])".into(),
            ValueType::Numbers => "numbers ([a, b, c, ...])".into(),
            ValueType::Text => "text".into(),
            ValueType::Choice(options) => format!("one of {}", options.join(", ")),
            ValueType::Label => "label text".into(),
            ValueType::Bool => "bool".into(),
            ValueType::Color => "color".into(),
            ValueType::Tex => "tex".into(),
            ValueType::TexTable => "table of tex cells".into(),
            ValueType::Code => "code".into(),
            ValueType::NodeRef(None) => "node reference".into(),
            ValueType::NodeRef(Some(ty)) => format!("reference to a `{ty}` node"),
            ValueType::Function(vars) => format!("function of ({})", vars.join(", ")),
            ValueType::VecFunction(vars, n) => {
                format!("function of ({}) giving a vec{n}", vars.join(", "))
            }
        }
    }

    /// Compact name for [`Registry::describe`]: `number`, `vec2`, `points`,
    /// `text`, `choice`, `label`, `bool`, `color`, `tex`, `ref`, `ref<axes>`,
    /// `fn(x)`.
    pub fn short_name(&self) -> String {
        match self {
            ValueType::Points => "points".into(),
            ValueType::Numbers => "numbers".into(),
            ValueType::Choice(_) => "choice".into(),
            ValueType::Label => "label".into(),
            ValueType::TexTable => "table".into(),
            ValueType::NodeRef(None) => "ref".into(),
            ValueType::NodeRef(Some(ty)) => format!("ref<{ty}>"),
            ValueType::Function(vars) => format!("fn({})", vars.join(", ")),
            ValueType::VecFunction(vars, n) => format!("fn({}) -> vec{n}", vars.join(", ")),
            other => other.name(),
        }
    }

    /// Whether expressions can read this type and tweens can animate it.
    pub fn is_numeric(&self) -> bool {
        matches!(
            self,
            ValueType::Number | ValueType::Vector(_) | ValueType::Points | ValueType::Numbers
        )
    }
}

/// One declared property of a node type.
#[derive(Debug, Clone, PartialEq)]
pub struct PropSpec {
    pub name: String,
    pub ty: ValueType,
    /// Value used when the node does not set the property.
    pub default: Option<Value>,
    /// If true and there is no default, the node must set the property.
    pub required: bool,
    /// One-line help text.
    pub help: String,
}

/// Descriptor of a node type.
#[derive(Debug, Clone)]
pub struct NodeType {
    pub name: String,
    /// One-line description of what the node is.
    pub help: String,
    pub props: Vec<PropSpec>,
    /// How the node turns into display items; `None` for nodes that are not
    /// drawn themselves, such as the camera.
    pub draw: Option<DrawFn>,
    /// The node's outline as a [`crate::shape::Shape`] in frame pixels, for
    /// path-family types. Drives drawing (unless `draw` overrides it) and
    /// shape morphs.
    pub geometry: Option<GeometryFn>,
    /// The node's glyph layout, for glyph-family types (formulas, text).
    pub layout: Option<LayoutFn>,
    /// Types in the same family can morph into each other ("path": any
    /// shape into any shape; "glyphs": formulas and text).
    pub family: Option<&'static str>,
    /// How a morph is drawn when its match rule is `auto`; `None` (or rule
    /// `crossfade`) crossfades.
    pub morph: Option<MorphFn>,
    /// Position props that can be dragged on the canvas: `vec2` in axes
    /// coordinates when the node has an `axes` prop, else in scene units;
    /// `vec3` in its view's 3D coordinates for a member of a 3D view.
    pub handles: Vec<String>,
    /// For a member of a 3D view: its 3D primitives. Such a node has no
    /// draw function; its view draws it, depth-sorted with the others.
    pub geometry3d: Option<crate::space::Geometry3dFn>,
    /// Keeps its shape when a group bends it (`matrix`, `warp`): its handle
    /// points move to where they map and it is drawn there as itself (dots,
    /// arrows, text). Other types bend with the plane.
    pub rigid: bool,
    /// Holds members: the nodes whose `group` prop names it (a `group`, a
    /// `group3d`). A clip on it reaches them.
    pub holds: bool,
    /// Drawn in the frame only: it cannot stand on a plane of a 3D view (a
    /// view, an inset of the scene, a trail of where something was drawn).
    pub screen: bool,
    /// Fills the frame behind everything (a grid): layout checks pass over
    /// it.
    pub backdrop: bool,
    /// Functions the node computes that expressions can call like a
    /// function prop (an ODE's `path(t)`); see [`Computed`].
    pub computed: Vec<Computed>,
    /// Follows another node over time: evaluation samples where its
    /// `target` was drawn over the last `length` frames, every `step`.
    pub traces: bool,
    /// Drawn around where its `target` is drawn now (a box, a brace along a
    /// target), so it already follows the target's pulse: a pulse that
    /// reaches both only tints it.
    pub surrounds: bool,
    /// Its `rotate` and `scale` turn and size it about its position (set by
    /// [`NodeType::transformable`]). Other types may use a prop named
    /// `scale` for something else (a 3D view's units).
    pub transformable: bool,
    /// Draws the file named by its `src` prop; hosts hand it over (see
    /// [`crate::assets`]).
    /// Props naming files it draws (`src` of an image, `fontFile` of
    /// text), each with the kind of file.
    pub assets: Vec<(&'static str, crate::assets::AssetKind)>,
    /// Checks the node as a whole when the scene is validated, for rules
    /// that span props (a network's edges against its vertices); an error
    /// is a Problem with code `invalid`.
    pub check: Option<CheckFn>,
    /// The props that turn, move or zoom the camera it is (a 3D view's
    /// `yaw`, `pitch`, ..., a camera's `center` and `width`), set by
    /// [`NodeType::camera`]. Tweens of them that run together are one
    /// camera move (see [`crate::edit::camera_moves`]).
    pub camera: Vec<&'static str>,
}

/// See [`NodeType::check`].
pub type CheckFn = fn(&crate::document::Node) -> Result<(), String>;

/// A function a node computes from its props, callable from expressions as
/// `node.name(args)`, like a function prop with no formula of its own: the
/// solution of an ODE at a time. Cannot be set; read-only.
#[derive(Debug, Clone)]
pub struct Computed {
    pub name: String,
    pub vars: Vec<String>,
    /// Length of the vector it gives.
    pub dim: usize,
    pub help: String,
    /// Prepare it from the node's values at a frame; `None` if the node
    /// cannot compute it.
    pub build: fn(&crate::scene::NodeState) -> Option<std::rc::Rc<dyn Sampled>>,
    /// What it depends on, as text: one evaluation (with the past frames of
    /// its trails) prepares it once per distinct key.
    pub key: fn(&crate::scene::NodeState) -> String,
    /// How far the node draws it (an ODE's domain end): evaluation then
    /// hands the drawing those samples ([`crate::scene::NodeState::solved`])
    /// so it is not computed twice.
    pub drawn: Option<fn(&crate::scene::NodeState) -> f64>,
}

/// A prepared [`Computed`] function.
pub trait Sampled: std::fmt::Debug {
    fn at(&self, args: &[f64]) -> Option<Vec<f64>>;
    /// Its samples from the start up to `t`, for drawing.
    fn until(&self, t: f64) -> Vec<Vec<f64>>;
}

impl NodeType {
    pub fn new(name: &str, help: &str) -> Self {
        NodeType {
            name: name.to_owned(),
            help: help.to_owned(),
            props: Vec::new(),
            draw: None,
            geometry: None,
            layout: None,
            family: None,
            morph: None,
            handles: Vec::new(),
            geometry3d: None,
            rigid: false,
            holds: false,
            screen: false,
            backdrop: false,
            computed: Vec::new(),
            traces: false,
            surrounds: false,
            transformable: false,
            assets: Vec::new(),
            check: None,
            camera: Vec::new(),
        }
    }

    /// Its camera props; see [`NodeType::camera`].
    pub fn camera(mut self, props: &[&'static str]) -> Self {
        self.camera = props.to_vec();
        self
    }

    /// Checked as a whole when validated; see [`NodeType::check`].
    pub fn checked(mut self, check: CheckFn) -> Self {
        self.check = Some(check);
        self
    }

    /// Draws the file its `src` names; see [`NodeType::asset`].
    pub fn asset(mut self, kind: crate::assets::AssetKind) -> Self {
        self.assets.push(("src", kind));
        self
    }

    /// Text can be set in a font file the scene names (`fontFile`).
    pub fn font_file(mut self) -> Self {
        self.assets
            .push(("fontFile", crate::assets::AssetKind::Font));
        self.optional(
            "fontFile",
            ValueType::Text,
            "A font file (.ttf, .otf, or the first font of a .ttc) to set the text in, relative to the scene file; what it lacks comes from the bundled faces. Overrides font, bold and italic.",
        )
    }

    /// A function the node computes; see [`Computed`].
    pub fn computed(
        mut self,
        name: &str,
        vars: &[&str],
        dim: usize,
        help: &str,
        build: fn(&crate::scene::NodeState) -> Option<std::rc::Rc<dyn Sampled>>,
        key: fn(&crate::scene::NodeState) -> String,
    ) -> Self {
        self.computed.push(Computed {
            name: name.to_owned(),
            vars: vars.iter().map(|v| (*v).to_owned()).collect(),
            dim,
            help: help.to_owned(),
            build,
            key,
            drawn: Some(crate::ode::drawn_until),
        });
        self
    }

    /// The computed function `name`, if the type has one.
    pub fn computed_fn(&self, name: &str) -> Option<&Computed> {
        self.computed.iter().find(|c| c.name == name)
    }

    /// Follows another node over time; see [`NodeType::traces`].
    pub fn traces(mut self) -> Self {
        self.traces = true;
        self
    }

    /// Drawn around its `target` as drawn; see [`NodeType::surrounds`].
    pub fn surrounds(mut self) -> Self {
        self.surrounds = true;
        self
    }

    /// Keeps its shape when a group bends it; see [`NodeType::rigid`].
    pub fn rigid(mut self) -> Self {
        self.rigid = true;
        self
    }

    /// Holds members; see [`NodeType::holds`].
    pub fn holds(mut self) -> Self {
        self.holds = true;
        self
    }

    /// Drawn in the frame only; see [`NodeType::screen`].
    pub fn screen_only(mut self) -> Self {
        self.screen = true;
        self
    }

    /// Drawn behind everything across the frame; see [`NodeType::backdrop`].
    pub fn backdrop(mut self) -> Self {
        self.backdrop = true;
        self
    }

    /// A member of a 3D view: a required `view` prop, and primitives the view
    /// projects and depth-sorts.
    pub fn in_view(mut self, geometry: crate::space::Geometry3dFn) -> Self {
        self.geometry3d = Some(geometry);
        self.required(
            "view",
            ValueType::NodeRef(Some("view3d".into())),
            "The 3D view this is drawn in.",
        )
    }

    fn push(
        mut self,
        name: &str,
        ty: ValueType,
        default: Option<Value>,
        required: bool,
        help: &str,
    ) -> Self {
        self.props.push(PropSpec {
            name: name.to_owned(),
            ty,
            default,
            required,
            help: help.to_owned(),
        });
        self
    }

    /// A property with a default value.
    pub fn prop(self, name: &str, ty: ValueType, default: impl Into<Value>, help: &str) -> Self {
        self.push(name, ty, Some(default.into()), false, help)
    }

    /// A property every node of this type must set.
    pub fn required(self, name: &str, ty: ValueType, help: &str) -> Self {
        self.push(name, ty, None, true, help)
    }

    /// A property that may be left unset.
    pub fn optional(self, name: &str, ty: ValueType, help: &str) -> Self {
        self.push(name, ty, None, false, help)
    }

    /// Declare a draggable position prop.
    pub fn handle(mut self, prop: &str) -> Self {
        self.handles.push(prop.to_owned());
        self
    }

    pub fn morph_with(mut self, morph: MorphFn) -> Self {
        self.morph = Some(morph);
        self
    }

    pub fn draw_with(mut self, draw: DrawFn) -> Self {
        self.draw = Some(draw);
        self
    }

    /// A path-family shape: drawn from its geometry (unless a draw function
    /// is also set) and morphable into any other shape.
    pub fn shape(mut self, geometry: GeometryFn) -> Self {
        self.geometry = Some(geometry);
        self.family = Some("path");
        self.morph = Some(draw::morph_shapes);
        if self.draw.is_none() {
            self.draw = Some(draw::draw_geometry);
        }
        self
    }

    /// A glyph-family node: drawn from its glyph layout and morphable into
    /// any other glyph node by matching glyphs.
    pub fn glyphs(mut self, layout: LayoutFn) -> Self {
        self.layout = Some(layout);
        self.family = Some("glyphs");
        self.morph = Some(draw::morph_glyphs);
        self.draw = Some(draw::draw_glyphs);
        self
    }

    /// `rotate` (degrees, counter-clockwise) and `scale` about `pos`.
    /// A `dash` prop: the outline solid, dashed or dotted.
    pub fn dashable(self) -> Self {
        self.prop(
            "dash",
            choice(&["solid", "dashed", "dotted"]),
            "solid",
            "Line style of the outline: solid, dashed or dotted.",
        )
    }

    pub fn transformable(mut self) -> Self {
        self.transformable = true;
        self.prop(
            "rotate",
            ValueType::Number,
            0.0,
            "Rotation about pos, in degrees counter-clockwise.",
        )
        .prop(
            "scale",
            ValueType::Number,
            1.0,
            "Size multiplier about pos.",
        )
    }

    /// `attach` (follow another node) and `offset`.
    pub fn attachable(self) -> Self {
        self.optional(
            "attach",
            ValueType::NodeRef(None),
            "Another node to follow: this node is drawn at that node's position plus offset, and its own pos is not used.",
        )
        .prop("offset", ValueType::Vector(2), [0.0, 0.5], "Offset from the attached node, in scene units.")
    }

    pub fn prop_spec(&self, name: &str) -> Option<&PropSpec> {
        self.props.iter().find(|p| p.name == name)
    }

    /// Lives in a 3D view (it names its `view`): a member the view draws,
    /// or a `group3d`.
    pub fn in_space(&self) -> bool {
        self.prop_spec("view").is_some()
    }
}

/// The set of node types a document may use.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    types: BTreeMap<String, NodeType>,
}

fn choice(options: &[&str]) -> ValueType {
    ValueType::Choice(options.iter().map(|s| (*s).to_owned()).collect())
}

/// An arrow's or a vector's `head`: the shape of its arrowheads.
fn arrowheads(t: NodeType) -> NodeType {
    t.prop(
        "head",
        choice(&["triangle", "stealth", "open", "circle", "square", "bar"]),
        "triangle",
        "Arrowhead shape: triangle, stealth (swept back), open (a chevron of strokes), circle, square, or bar (across the end); tip sets its size.",
    )
}

impl Registry {
    /// A registry with no node types.
    pub fn new() -> Self {
        Registry::default()
    }

    /// The built-in 2D node types.
    ///
    /// Sizes and positions are in scene units, angles in degrees. The default
    /// camera shows 16 units across the frame, centred on the origin, with y
    /// pointing up.
    pub fn builtin() -> Self {
        use ValueType::*;
        let axes_ref = || NodeRef(Some("axes".into()));
        // Nodes placed by coordinates can use axes or a number line.
        let coords_ref = || NodeRef(Some("axes|numberLine".into()));
        let plot_ref = || NodeRef(Some("plot".into()));
        let mut r = Registry::new();
        let op = |t: NodeType| t.prop("opacity", Number, 1.0, "0 is invisible, 1 is opaque.");

        r.register(
            NodeType::new(
                "camera",
                "What the frame shows. Optional; the first camera node is used. Tween its props to pan and zoom.",
            )
            .prop("center", Vector(2), [0.0, 0.0], "Scene point at the centre of the frame.")
            .prop("width", Number, 16.0, "Scene units visible across the frame.")
            .prop("background", Color, "#14161a", "Background colour.")
            .camera(&["center", "width"]),
        );
        r.register(
            op(NodeType::new(
                "axes",
                "A 2D coordinate system that plots and dots can be placed in.",
            )
            .prop(
                "pos",
                Vector(2),
                [0.0, 0.0],
                "Centre of the axes box, in scene units.",
            )
            .prop(
                "size",
                Vector(2),
                [8.0, 6.0],
                "Width and height of the axes box, in scene units.",
            )
            .prop(
                "xRange",
                Vector(2),
                [-5.0, 5.0],
                "x values at the left and right edges.",
            )
            .prop(
                "yRange",
                Vector(2),
                [-5.0, 5.0],
                "y values at the bottom and top edges.",
            )
            .prop(
                "ticks",
                Vector(2),
                [1.0, 1.0],
                "Tick spacing along x and y; 0 hides ticks.",
            )
            .prop("labels", Bool, true, "Show numbers at the ticks.")
            .prop(
                "xScale",
                choice(&["linear", "log"]),
                "linear",
                "linear, or log (base 10: ticks at powers of ten, the range positive).",
            )
            .prop(
                "yScale",
                choice(&["linear", "log"]),
                "linear",
                "linear, or log (base 10: ticks at powers of ten, the range positive).",
            )
            .optional(
                "xLabel",
                Tex,
                "TeX label at the end of the x axis, e.g. \"x\".",
            )
            .optional(
                "yLabel",
                Tex,
                "TeX label at the top of the y axis, e.g. \"f(x)\".",
            )
            .prop(
                "labelSize",
                Number,
                0.4,
                "Size of the axis labels, in scene units.",
            )
            .prop("grid", Bool, false, "Faint grid lines at the ticks.")
            .prop(
                "tips",
                Bool,
                false,
                "Arrowheads at the positive ends of the axes.",
            )
            .prop("color", Color, "#b8bfcc", "Line and label colour.")
            .prop("width", Number, 0.03, "Line width, in scene units."))
            .handle("pos")
            .draw_with(draw::draw_axes),
        );
        r.register(
            op(NodeType::new(
                "numberLine",
                "A number line with ticks and numbers. Dots, lines, arrows and shapes can be placed on it through their axes prop (y is measured in the same unit, upwards).",
            )
            .prop("pos", Vector(2), [0.0, 0.0], "Centre of the line, in scene units.")
            .prop("length", Number, 10.0, "Length in scene units.")
            .prop("range", Vector(2), [-5.0, 5.0], "Values at the left and right ends.")
            .prop("step", Number, 1.0, "Tick spacing; 0 hides ticks and numbers.")
            .prop("numbers", Bool, true, "Show numbers under the ticks.")
            .optional("decimals", Number, "Decimals in the numbers; unset trims trailing zeros.")
            .prop("tips", choice(&["none", "end", "both"]), "none", "Arrowheads at the ends.")
            .prop("tickSize", Number, 0.2, "Tick length, in scene units.")
            .prop("labelSize", Number, 0.3, "Size of the numbers, in scene units.")
            .prop("color", Color, "#b8bfcc", "Line and number colour.")
            .prop("width", Number, 0.03, "Line width, in scene units."))
            .handle("pos")
            .draw_with(draw::draw_number_line)
            .shape(figures::number_line),
        );
        r.register(
            op(arrowheads(
                NodeType::new(
                    "vector",
                    "An arrow from from to to, usually on axes; from defaults to the origin.",
                )
                .optional(
                    "axes",
                    coords_ref(),
                    "If set, from and to are in these axes' coordinates.",
                )
                .prop("from", Vector(2), [0.0, 0.0], "Tail.")
                .prop("to", Vector(2), [2.0, 1.0], "Head.")
                .prop(
                    "tips",
                    choice(&["end", "start", "both"]),
                    "end",
                    "Which ends have arrowheads.",
                ),
            )
            .prop("color", Color, "#ffd75e", "Colour.")
            .prop("width", Number, 0.05, "Shaft width, in scene units.")
            .optional(
                "tip",
                Number,
                "Arrowhead length in scene units (a circle's or square's width, a bar's length); default min(0.35, a quarter of the arrow).",
            ))
            .handle("from")
            .handle("to")
            .dashable()
            .rigid()
            .shape(figures::arrow),
        );
        r.register(
            op(NodeType::new(
                "readout",
                "A number shown as a formula, live: set value to an expression (e.g. a param) and it updates every frame.",
            )
            .prop("value", Number, 0.0, "The number, usually an expression.")
            .prop("decimals", Number, 2.0, "Digits after the decimal point.")
            .prop("prefix", Tex, "", "TeX before the number, e.g. \"a = \".")
            .prop("suffix", Tex, "", "TeX after the number, e.g. \"\\,\\text{cm}\".")
            .prop("pos", Vector(2), [0.0, 0.0], "Centre of the width, on the math axis, in scene units.")
            .prop("size", Number, 0.6, "Font size (one em) in scene units.")
            .prop("color", Color, "#ffffff", "Colour."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .glyphs(|n, _| figures::readout_layout(n)),
        );
        r.register(
            op(NodeType::new(
                "table",
                "A table of formulas: `rows` of TeX cells, `&` between cells and `\\` between rows. Rows are parts r1, r2, ...; cells r1c1, r1c2, ...: clips can bring them in, take them away or highlight them one at a time.",
            )
            .required("rows", TexTable, r#"The cells, e.g. "x & x^2 \\ 1 & 1 \\ 2 & 4" (in JSON: "x & x^2 \\\\ 1 & 1 \\\\ 2 & 4")."#)
            .prop("pos", Vector(2), [0.0, 0.0], "Centre, in scene units.")
            .prop("size", Number, 0.5, "Font size (one em) of the cells, in scene units.")
            .prop("align", Text, "c", "How each column's cells align: l, c or r per column (the last repeats), e.g. \"lr\".")
            .prop("lines", choice(&["header", "grid", "rows", "none"]), "header", "Rules: under the first row (header), between every row and column and around (grid), between rows (rows), or none.")
            .prop("color", Color, "#ffffff", "Colour of the cells and rules."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .glyphs(|n, _| figures::table_layout(n)),
        );
        r.register(
            op(NodeType::new(
                "barChart",
                "A bar chart: `values` as bars over a value axis, with `labels` under them. Parts: axis, bar1, bar2, ... (each bar with its number and label). Tween `values` to change the bars; `grow` with origin bottom raises them.",
            )
            .required("values", Numbers, "The bars' values, e.g. [3, 5, 2].")
            .optional("labels", TexTable, r#"TeX labels under the bars, `&` between them, e.g. "A & B & C"."#)
            .prop("pos", Vector(2), [0.0, 0.0], "Centre, in scene units.")
            .prop("width", Number, 6.0, "Width of the bars' area, in scene units.")
            .prop("height", Number, 3.5, "Height of the value axis, in scene units.")
            .prop("size", Number, 0.35, "Size of the numbers and labels (one em), in scene units.")
            .optional("yRange", Vector(2), "Values at the bottom and top of the axis; default from the values, to round ticks.")
            .prop("ticks", Number, 0.0, "Tick spacing on the value axis (0: a round step for about five ticks).")
            .prop("decimals", Number, 0.0, "Digits after the decimal point of the numbers.")
            .prop("showValues", Bool, false, "Show each bar's value on top of it.")
            .prop("barWidth", Number, 0.7, "Width of a bar, as a fraction of its slot.")
            .prop("barColor", Color, "#58c4dd", "Colour of the bars.")
            .optional("colors", Text, "Colours of the bars in turn, separated by commas (they repeat), e.g. \"#fc6255, #83c167\".")
            .prop("color", Color, "#b8bfcc", "Colour of the axis, numbers and labels."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .glyphs(|n, _| crate::charts::bar_layout(n))
            .checked(crate::charts::check),
        );
        r.register(
            op(NodeType::new(
                "network",
                "A network (a graph): vertices joined by edges, laid out on a circle, by forces, as a tree or on a grid. Each vertex is a part named after it and each edge a part named after its ends (a_b), so they come in, highlight and morph one by one.",
            )
            .prop("edges", Text, crate::network::DEFAULT_EDGES, "The edges, commas between them: `a-b` (a line), `a->b` (an arrow), `a-b: 4` (with a TeX label). Vertices they name are added in order.")
            .optional("vertices", Text, "The vertices in order, commas between them (names of letters, digits and _), e.g. \"a, b, c\"; default the ones the edges name.")
            .prop("layout", choice(&["circle", "force", "tree", "grid"]), "circle", "circle (clockwise from the top), force (springs along the edges), tree (layers from `root`) or grid (rows from the top left).")
            .optional("root", Text, "The vertex at the top of a tree layout (default the first).")
            .optional("labels", TexTable, "TeX labels for the vertices in order, `&` between them; default their names.")
            .prop("showLabels", Bool, true, "Write the labels in the vertices (otherwise vertices are filled dots).")
            .prop("pos", Vector(2), [0.0, 0.0], "Centre, in scene units.")
            .prop("width", Number, 5.0, "Width of the area it is laid out in, in scene units.")
            .prop("height", Number, 3.5, "Height of the area it is laid out in, in scene units.")
            .prop("radius", Number, 0.3, "Radius of a vertex, in scene units.")
            .prop("size", Number, 0.4, "Size of the labels (one em), in scene units.")
            .prop("lineWidth", Number, 0.04, "Width of the edges and the vertices' outlines, in scene units.")
            .prop("color", Color, "#58c4dd", "Colour of the vertices and labels.")
            .prop("edgeColor", Color, "#b8bfcc", "Colour of the edges."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .glyphs(|n, _| crate::network::layout(n))
            .checked(crate::network::check),
        );
        r.register(
            op(NodeType::new(
                "code",
                "A code block in a monospaced face, coloured for its `language`. Each line is a part (line1, line2, ...): bring lines in one by one or highlight them; `write` types it out.",
            )
            .required("src", Code, "The code; lines are separated by line breaks (\\n in JSON).")
            .prop("language", choice(crate::code::LANGUAGES), "plain", "How to colour it: keywords, strings, numbers, comments, function and type names.")
            .prop("pos", Vector(2), [0.0, 0.0], "Centre, in scene units.")
            .prop("size", Number, 0.32, "Font size (one em), in scene units.")
            .prop("color", Color, "#dfe3ea", "Colour of plain text (names, and everything in `plain`).")
            .prop("lineNumbers", Bool, false, "Number the lines in a gutter.")
            .prop("tabSize", Number, 4.0, "Columns a tab advances to.")
            .prop("background", Color, "#1f232b", "A panel behind the code (transparent for none)."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .glyphs(|n, _| crate::code::layout(n)),
        );
        r.register(
            op(
                NodeType::new("plot", "The graph of y = fn(x) drawn in an axes node.")
                    .required("axes", axes_ref(), "Id of the axes to draw in.")
                    .required(
                        "fn",
                        Function(vec!["x".into()]),
                        "Expression in x, e.g. { \"expr\": \"x^2\" }.",
                    )
                    .optional(
                        "domain",
                        Vector(2),
                        "x interval to draw; defaults to the axes' xRange.",
                    )
                    .prop("samples", Number, 240.0, "Number of line segments.")
                    .prop("color", Color, "#58c4dd", "Line colour.")
                    .prop("width", Number, 0.06, "Line width, in scene units."),
            )
            .dashable()
            .shape(figures::plot),
        );
        r.register(
            op(NodeType::new(
                "curve",
                "A curve given point by point: fn(t) -> [x, y] over the domain (circles, spirals, cycloids, Lissajous figures). It draws on from the start of the domain.",
            )
            .optional("axes", coords_ref(), "If set, points (and pos) are in these axes' coordinates.")
            .prop("pos", Vector(2), [0.0, 0.0], "Where the curve's origin goes.")
            .required(
                "fn",
                VecFunction(vec!["t".into()], 2),
                "The point for t, e.g. { \"expr\": \"[cos(t), sin(2 * t)]\" }.",
            )
            .prop("domain", Vector(2), [0.0, std::f64::consts::TAU], "t extent.")
            .prop("samples", Number, 240.0, "Number of line segments (at most 10000).")
            .prop("color", Color, "#58c4dd", "Line colour.")
            .prop("width", Number, 0.06, "Line width, in scene units."))
            .handle("pos")
            .dashable()
            .shape(figures::curve),
        );
        r.register(
            op(NodeType::new(
                "polar",
                "A polar curve: radius fn(theta) at each angle theta (radians) of the domain, around pos (roses, cardioids, spirals).",
            )
            .optional("axes", coords_ref(), "If set, pos and the radius are in these axes' coordinates.")
            .prop("pos", Vector(2), [0.0, 0.0], "The pole (centre).")
            .required(
                "fn",
                Function(vec!["theta".into()]),
                "The radius as an expression in theta, e.g. { \"expr\": \"1 + cos(theta)\" } for a cardioid.",
            )
            .prop("domain", Vector(2), [0.0, std::f64::consts::TAU], "theta extent, in radians.")
            .prop("samples", Number, 360.0, "Number of line segments (at most 10000).")
            .prop("color", Color, "#58c4dd", "Line colour.")
            .prop("width", Number, 0.06, "Line width, in scene units."))
            .handle("pos")
            .dashable()
            .shape(figures::polar),
        );
        r.register(
            op(NodeType::new(
                "implicit",
                "The curve where fn(x, y) = 0 on axes (circles, ellipses, lemniscates, level curves), traced on a grid.",
            )
            .required("axes", coords_ref(), "The axes it is drawn in.")
            .required(
                "fn",
                Function(vec!["x".into(), "y".into()]),
                "An expression in x and y; the curve is where it is 0, e.g. { \"expr\": \"x^2 + y^2 - 4\" }.",
            )
            .optional("xRange", Vector(2), "x extent to trace; the axes' x range if unset.")
            .optional("yRange", Vector(2), "y extent to trace; the axes' y range if unset.")
            .prop("resolution", Number, 60.0, "Grid cells along each axis (at most 120): more finds finer detail.")
            .prop("color", Color, "#58c4dd", "Line colour.")
            .prop("width", Number, 0.06, "Line width, in scene units."))
            .dashable()
            .shape(figures::implicit),
        );
        r.register(
            op(NodeType::new(
                "angle",
                "An angle mark at the vertex pos between the arms towards from and to: an arc, or a square for a right angle (`mark`). Draw the arms with lines.",
            )
            .optional(
                "axes",
                coords_ref(),
                "If set, pos, from and to are in these axes' coordinates (the mark's size stays in scene units).",
            )
            .prop("pos", Vector(2), [0.0, 0.0], "The vertex.")
            .prop("from", Vector(2), [1.0, 0.0], "A point on the first arm.")
            .prop("to", Vector(2), [0.0, 1.0], "A point on the second arm.")
            .prop("radius", Number, 0.4, "Size of the mark, in scene units.")
            .prop("mark", choice(&["arc", "square"]), "arc", "An arc, or the square of a right angle.")
            .prop("color", Color, "#ffffff", "Outline colour.")
            .prop("fill", Color, "transparent", "Fill colour (the wedge or square inside the mark).")
            .prop("width", Number, 0.04, "Outline width, in scene units."))
            .handle("pos")
            .handle("from")
            .handle("to")
            .dashable()
            .rigid()
            .shape(figures::angle),
        );
        r.register(
            op(NodeType::new("dot", "A filled circle.")
                .optional(
                    "axes",
                    coords_ref(),
                    "If set, pos is in these axes' coordinates.",
                )
                .prop(
                    "pos",
                    Vector(2),
                    [0.0, 0.0],
                    "Centre: axes coordinates if axes is set, else scene units.",
                )
                .prop("radius", Number, 0.1, "Radius, in scene units.")
                .prop("color", Color, "#ffd75e", "Fill colour."))
            .handle("pos")
            .rigid()
            .draw_with(draw::draw_dot)
            .shape(figures::dot),
        );
        r.register(op(NodeType::new(
            "math",
            "A formula in TeX math. Morphs match equal glyphs and move them; the rest fades.",
        )
        .required(
            "src",
            Tex,
            r#"TeX math, e.g. "f(x) = x^2" or \frac{a}{b} (in JSON: "\\frac{a}{b}"); words need \text{...}; \\ starts a row and & aligns rows; \begin{pmatrix}...\end{pmatrix}, cases, aligned; \textcolor{red}{x}; \% and \$ for a percent or dollar sign."#,
        )
        .prop("pos", Vector(2), [0.0, 0.0], "Centre of the formula's width, on its math axis, in scene units.")
        .prop("size", Number, 0.6, "Font size (one em), in scene units.")
        .prop("color", Color, "#ffffff", "Text colour."))
        .transformable()
        .attachable()
        .handle("pos")
        .rigid()
        .glyphs(|n, _| figures::math_layout(n)));
        r.register(
            op(NodeType::new(
                "text",
                "Plain upright text, e.g. a label. Morphs with formulas and other text.",
            )
            .required("src", Label, "The text; a line break (\\n in JSON) starts a new line, and each line is a part (line1, line2, ...) when there are several.")
            .prop(
                "pos",
                Vector(2),
                [0.0, 0.0],
                "Centre of the text's width, on its baseline-centre line, in scene units.",
            )
            .prop("size", Number, 0.5, "Font size (one em), in scene units.")
            .prop("color", Color, "#ffffff", "Text colour.")
            .prop("font", choice(&["serif", "sans", "mono"]), "serif", "serif (Latin Modern), sans (DejaVu Sans) or mono (DejaVu Sans Mono). What a face lacks comes from DejaVu Sans.")
            .prop("bold", Bool, false, "Bold.")
            .prop("italic", Bool, false, "Italic (oblique in sans and mono).")
            .prop("wrap", Number, 0.0, "Line width in scene units: longer lines wrap at spaces (0: no wrapping).")
            .prop("align", choice(&["center", "left", "right"]), "center", "How lines line up when there are several.")
            .prop("lineHeight", Number, 1.25, "Baseline to baseline, in em.")
            .prop("markup", Bool, false, "Read **bold**, *italic* and $math$ (TeX) in the text; \\ escapes the next character."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .glyphs(figures::text_layout)
            .font_file(),
        );
        r.register(
            op(NodeType::new(
                "list",
                "A bulleted or numbered list: one item per line of `items`, two leading spaces nesting an item a level. Items are text with markup (**bold**, *italic*, $math$), wrapped to `wrap`. Each item is a part (item1, item2, ...), so items come in one at a time.",
            )
            .required("items", Label, "The items, one per line (\\n in JSON); two leading spaces nest an item one level deeper.")
            .prop("bullet", choice(&["dot", "dash", "number", "none"]), "dot", "dot (then circle and square for deeper levels), dash, number (1., then a. and i.) or none.")
            .prop("pos", Vector(2), [0.0, 0.0], "Centre of the list's width, in scene units.")
            .prop("size", Number, 0.45, "Font size (one em), in scene units.")
            .prop("color", Color, "#ffffff", "Text colour.")
            .prop("font", choice(&["serif", "sans", "mono"]), "serif", "serif (Latin Modern), sans (DejaVu Sans) or mono (DejaVu Sans Mono).")
            .prop("bold", Bool, false, "Bold.")
            .prop("italic", Bool, false, "Italic (oblique in sans and mono).")
            .prop("wrap", Number, 0.0, "Width of the list in scene units: longer items wrap, indented under their first line (0: no wrapping).")
            .prop("lineHeight", Number, 1.25, "Baseline to baseline within an item, in em.")
            .prop("indent", Number, 1.5, "How much further each level is indented, in em.")
            .prop("gap", Number, 0.3, "Extra space between items, in em.")
            .prop("markup", Bool, true, "Read **bold**, *italic* and $math$ (TeX) in the items; \\ escapes the next character."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .glyphs(figures::list_layout)
            .font_file(),
        );

        // Lines and arrows.
        let ends = |t: NodeType| {
            t.optional(
                "axes",
                coords_ref(),
                "If set, from and to are in these axes' coordinates.",
            )
            .prop("from", Vector(2), [-1.0, 0.0], "Start point.")
            .prop("to", Vector(2), [1.0, 0.0], "End point.")
            .handle("from")
            .handle("to")
        };
        let bowed = |t: NodeType, what: &str| {
            t.prop(
                "arc",
                Number,
                0.0,
                &format!(
                    "Bows the {what} into a circular arc that turns this many degrees from from to to: 0 is straight; positive turns counter-clockwise, so a left-to-right {what} bows downwards; at most {} either way.",
                    figures::MAX_ARC
                ),
            )
        };
        r.register(
            op(bowed(
                ends(NodeType::new(
                    "line",
                    "A line segment, straight or bowed into an arc (arc).",
                )),
                "line",
            )
            .prop("color", Color, "#ffffff", "Line colour.")
            .prop("width", Number, 0.04, "Line width, in scene units."))
            .dashable()
            .shape(figures::line),
        );
        r.register(
            op(arrowheads(
                bowed(
                    ends(NodeType::new(
                        "arrow",
                        "An arrow, straight or bowed into an arc (arc); set tips for a double arrow or a plain line with heads, and head for their shape.",
                    )),
                    "arrow",
                )
                .prop(
                    "tips",
                    choice(&["end", "start", "both"]),
                    "end",
                    "Which ends have arrowheads.",
                ),
            )
            .prop("color", Color, "#ffffff", "Arrow colour.")
            .prop("width", Number, 0.05, "Shaft width, in scene units.")
            .optional(
                "tip",
                Number,
                "Arrowhead length in scene units (a circle's or square's width, a bar's length); default min(0.35, a quarter of the arrow).",
            ))
            .dashable()
            .rigid()
            .shape(figures::arrow),
        );
        r.register(
            op(ends(NodeType::new(
                "brace",
                "A curly brace along a segment, bulging to its right side; or, with `target`, along one side of another node or of a part of a formula.",
            ))
            .prop(
                "depth",
                Number,
                0.25,
                "How far the brace bulges, in scene units.",
            )
            .optional(
                "target",
                NodeRef(None),
                "If set, the brace runs along a side of this node instead of from `from` to `to`.",
            )
            .optional(
                "part",
                Text,
                "With target: a part of the target formula (\\part{name}{...}) to brace instead of all of it.",
            )
            .prop(
                "side",
                choice(&["below", "above", "left", "right"]),
                "below",
                "With target: the side the brace runs along, bulging away.",
            )
            .prop("gap", Number, 0.1, "With target: space between the brace and what it braces, in scene units.")
            .prop("color", Color, "#ffffff", "Line colour.")
            .prop("width", Number, 0.04, "Line width, in scene units."))
            .dashable()
            .surrounds()
            .shape(figures::brace),
        );

        // Closed shapes, placed by pos.
        let closed = |t: NodeType, color: &str| {
            op(t.prop("color", Color, color, "Outline colour.")
                .prop("fill", Color, "transparent", "Fill colour.")
                .prop("width", Number, 0.04, "Outline width, in scene units."))
            .transformable()
            .attachable()
            .handle("pos")
        };
        r.register(
            op(NodeType::new(
                "box",
                "A box (or ellipse) around another node, or around a part of a formula (`part`). It follows the node as drawn, growing with it through a pulse, and draws on, morphs and exits like any outline: morph one box into another to move the highlight from one part to the next.",
            )
            .required("target", NodeRef(None), "The node to go around (a group: all its members).")
            .optional(
                "part",
                Text,
                "A part of the target formula (\\part{name}{...} in its TeX) to go around instead of all of it.",
            )
            .prop("shape", choice(&["rect", "ellipse"]), "rect", "A rectangle, or an ellipse through its corners.")
            .prop("padding", Number, 0.1, "Space around what it goes around, in scene units.")
            .prop("radius", Number, 0.0, "Corner radius of a rectangle, in scene units.")
            .prop("color", Color, "#ffff00", "Outline colour.")
            .prop("fill", Color, "transparent", "Fill colour.")
            .prop("width", Number, 0.04, "Outline width, in scene units."))
            .dashable()
            .surrounds()
            .shape(figures::surround),
        );
        r.register(
            closed(
                NodeType::new("circle", "A circle.")
                    .optional(
                        "axes",
                        coords_ref(),
                        "If set, pos is in these axes' coordinates (radius stays in scene units).",
                    )
                    .prop("pos", Vector(2), [0.0, 0.0], "Centre.")
                    .prop("radius", Number, 1.0, "Radius, in scene units."),
                "#fc6255",
            )
            .dashable()
            .shape(figures::circle),
        );
        r.register(
            closed(
                NodeType::new("ellipse", "An ellipse.")
                    .prop("pos", Vector(2), [0.0, 0.0], "Centre.")
                    .prop(
                        "size",
                        Vector(2),
                        [2.0, 1.0],
                        "Width and height, in scene units.",
                    ),
                "#9a72ac",
            )
            .dashable()
            .shape(figures::ellipse),
        );
        r.register(
            closed(
                NodeType::new("rect", "A rectangle, optionally with rounded corners.")
                    .prop("pos", Vector(2), [0.0, 0.0], "Centre.")
                    .prop(
                        "size",
                        Vector(2),
                        [4.0, 2.0],
                        "Width and height, in scene units.",
                    )
                    .prop("radius", Number, 0.0, "Corner radius, in scene units."),
                "#ffffff",
            )
            .dashable()
            .shape(figures::rect),
        );
        r.register(
            closed(
                NodeType::new(
                    "polygon",
                    "A closed polygon through points given relative to pos.",
                )
                .prop(
                    "pos",
                    Vector(2),
                    [0.0, 0.0],
                    "Where the points' origin sits.",
                )
                .prop(
                    "points",
                    Points,
                    [0.0, 1.0, -0.866, -0.5, 0.866, -0.5],
                    "Corners relative to pos: [x1, y1, x2, y2, ...].",
                ),
                "#58c4dd",
            )
            .dashable()
            .shape(figures::polygon),
        );
        r.register(
            closed(
                NodeType::new(
                    "regularPolygon",
                    "A regular polygon (triangle, square, hexagon, ...).",
                )
                .prop("pos", Vector(2), [0.0, 0.0], "Centre.")
                .prop(
                    "radius",
                    Number,
                    1.0,
                    "Distance from the centre to each corner.",
                )
                .prop("sides", Number, 6.0, "Number of corners (3 or more)."),
                "#83c167",
            )
            .dashable()
            .shape(figures::regular_polygon),
        );
        r.register(
            closed(
                NodeType::new("star", "A star with `points` tips, the first straight up.")
                    .prop("pos", Vector(2), [0.0, 0.0], "Centre.")
                    .prop(
                        "radius",
                        Number,
                        1.0,
                        "Distance from the centre to each tip.",
                    )
                    .prop(
                        "inner",
                        Number,
                        0.45,
                        "Distance to each notch, as a fraction of the radius.",
                    )
                    .prop("points", Number, 5.0, "Number of tips (2 or more)."),
                "#ffd75e",
            )
            .dashable()
            .shape(figures::star),
        );
        r.register(
            closed(
                NodeType::new(
                    "ring",
                    "A ring (annulus): a disc with a round hole in its middle.",
                )
                .prop("pos", Vector(2), [0.0, 0.0], "Centre.")
                .prop("radius", Number, 1.0, "Outer radius.")
                .prop(
                    "inner",
                    Number,
                    0.6,
                    "Inner radius, as a fraction of the outer (0: a disc).",
                ),
                "#58c4dd",
            )
            .dashable()
            .shape(figures::ring),
        );
        r.register(
            closed(
                NodeType::new(
                    "sector",
                    "A slice of a disc (a pie slice), or of a ring with `inner` above 0, from angle `start` sweeping `sweep` degrees.",
                )
                .prop("pos", Vector(2), [0.0, 0.0], "Centre of the disc.")
                .prop("radius", Number, 1.0, "Outer radius.")
                .prop("inner", Number, 0.0, "Inner radius, as a fraction of the outer (0: a pie slice).")
                .prop("start", Number, 0.0, "Start angle in degrees (0 is to the right, counter-clockwise).")
                .prop("sweep", Number, 60.0, "Angle covered, in degrees (negative is clockwise)."),
                "#fc6255",
            )
            .dashable()
            .shape(figures::sector),
        );
        let outline_ref = || {
            NodeRef(Some(
                "circle|ellipse|rect|polygon|regularPolygon|star|ring|sector|boolean".into(),
            ))
        };
        r.register(
            op(NodeType::new(
                "magnifier",
                "An inset showing part of the scene enlarged: what the nodes before it in the document draw around `source`, `zoom` times larger, in a box (or circle) at `pos`, joined to the region by lines. Put it after what it shows.",
            )
            .prop("pos", Vector(2), [4.0, 2.0], "Centre of the inset, in scene units.")
            .prop("size", Vector(2), [3.0, 2.0], "Width and height of the inset, in scene units.")
            .prop("source", Vector(2), [0.0, 0.0], "Centre of the region it enlarges, in scene units.")
            .prop("zoom", Number, 3.0, "How many times larger the inset shows it.")
            .prop("shape", choice(&["rect", "circle"]), "rect", "rect, or circle (an ellipse when the size is not square).")
            .prop("color", Color, "#ffffff", "Colour of the border, the region's outline and the joining lines.")
            .prop("width", Number, 0.04, "Width of the border, in scene units.")
            .optional("background", Color, "Fill behind the enlarged copy (default the camera's background; transparent to see through).")
            .prop("showSource", Bool, true, "Outline the region and join it to the inset."))
            .handle("pos")
            .handle("source")
            .screen_only()
            .draw_with(crate::lens::draw_magnifier),
        );
        r.register(
            op(NodeType::new(
                "boolean",
                "Two closed shapes combined into one outline: their union, intersection (the overlap of a Venn diagram), difference or exclusive or. It follows the shapes as they move, turn and scale.",
            )
            .required("a", outline_ref(), "The first shape (a closed shape or another boolean).")
            .required("b", outline_ref(), "The second shape.")
            .prop(
                "op",
                choice(&["intersection", "union", "difference", "xor"]),
                "intersection",
                "intersection (inside both), union (inside either), difference (inside a, not b) or xor (inside exactly one).",
            )
            .prop("color", Color, "#ffd75e", "Outline colour.")
            .prop("fill", Color, "#ffd75e55", "Fill colour.")
            .prop("width", Number, 0.04, "Outline width, in scene units."))
            .dashable()
            .shape(figures::boolean),
        );
        r.register(
            op(NodeType::new("arc", "Part of a circle's outline.")
                .prop("pos", Vector(2), [0.0, 0.0], "Centre of the circle.")
                .prop("radius", Number, 1.0, "Radius, in scene units.")
                .prop(
                    "start",
                    Number,
                    0.0,
                    "Start angle in degrees (0 is to the right, counter-clockwise).",
                )
                .prop(
                    "sweep",
                    Number,
                    90.0,
                    "Angle covered, in degrees (negative is clockwise).",
                )
                .prop("color", Color, "#ffffff", "Line colour.")
                .prop("width", Number, 0.04, "Line width, in scene units."))
            .transformable()
            .attachable()
            .handle("pos")
            .dashable()
            .shape(figures::arc),
        );

        // Graph extras.
        r.register(
            op(NodeType::new("tangent", "The tangent line to a plot at x.")
                .required("plot", plot_ref(), "The plot to touch.")
                .prop("x", Number, 0.0, "Where to touch, in the plot's x units.")
                .prop("length", Number, 3.0, "Line length, in scene units.")
                .prop("color", Color, "#ffd75e", "Line colour.")
                .prop("width", Number, 0.04, "Line width, in scene units."))
            .dashable()
            .shape(figures::tangent),
        );
        r.register(
            op(NodeType::new(
                "area",
                "The region between a plot and the x axis (or another plot, `bound`) over an interval.",
            )
            .required("plot", plot_ref(), "The plot that bounds the region.")
            .optional(
                "bound",
                plot_ref(),
                "If set, the region between the two plots instead of down to the x axis.",
            )
            .prop(
                "domain",
                Vector(2),
                [0.0, 1.0],
                "x interval, in the plot's x units.",
            )
            .prop("color", Color, "#58c4dd", "Fill colour.")
            .prop("fillOpacity", Number, 0.35, "Opacity of the fill."))
            .shape(figures::area),
        );
        r.register(
            op(
                NodeType::new("riemann", "Rectangles approximating the area under a plot.")
                    .required("plot", plot_ref(), "The plot to approximate.")
                    .prop(
                        "domain",
                        Vector(2),
                        [0.0, 1.0],
                        "x interval, in the plot's x units.",
                    )
                    .prop("count", Number, 8.0, "Number of rectangles.")
                    .prop(
                        "sample",
                        choice(&["left", "mid", "right"]),
                        "left",
                        "Where each rectangle meets the curve.",
                    )
                    .prop("color", Color, "#83c167", "Fill colour.")
                    .prop("fillOpacity", Number, 0.6, "Opacity of the fill."),
            )
            .dashable()
            .shape(figures::riemann),
        );
        r.register(
            op(NodeType::new(
                "view3d",
                "A 3D view: a viewport in the scene with a camera that orbits a target. Nodes with a `view` prop (axes3d, surface, ...) are drawn in it, nearest last. Tween yaw and pitch to turn it.",
            )
            .prop("pos", Vector(2), [0.0, 0.0], "Where the target appears, in scene units.")
            .prop("scale", Number, 1.0, "Scene units per 3D unit.")
            .prop("yaw", Number, 30.0, "Camera angle around the vertical (z) axis, in degrees.")
            .prop("pitch", Number, 25.0, "Camera height angle, in degrees: 0 level, 90 straight down.")
            .prop("roll", Number, 0.0, "Turns the picture about the line of sight, in degrees, counter-clockwise.")
            .prop("target", Vector(3), [0.0, 0.0, 0.0], "The 3D point the camera looks at.")
            .prop("distance", Number, 0.0, "Camera distance from the target for perspective, in 3D units; 0 is orthographic (no perspective).")
            .prop("light", Vector(3), [1.0, 0.5, 2.0], "Direction the light comes from, for shading surfaces."))
            .handle("pos")
            .screen_only()
            .camera(&["yaw", "pitch", "roll", "target", "distance", "scale"])
            .draw_with(crate::space::draw_view),
        );
        r.register(
            op(NodeType::new(
                "axes3d",
                "Three axes in a 3D view, with ticks, numbers and axis names.",
            )
            .prop("xRange", Vector(2), [-3.0, 3.0], "x extent, in 3D units.")
            .prop("yRange", Vector(2), [-3.0, 3.0], "y extent, in 3D units.")
            .prop(
                "zRange",
                Vector(2),
                [-2.0, 2.0],
                "z extent (up), in 3D units.",
            )
            .prop("ticks", Number, 1.0, "Tick spacing; 0 hides ticks.")
            .prop("labels", Bool, true, "Show numbers at the ticks.")
            .prop("xLabel", Tex, "x", "TeX name at the end of the x axis.")
            .prop("yLabel", Tex, "y", "TeX name at the end of the y axis.")
            .prop("zLabel", Tex, "z", "TeX name at the top of the z axis.")
            .prop(
                "labelSize",
                Number,
                0.3,
                "Size of the numbers, in scene units.",
            )
            .prop("grid", Bool, false, "A faint grid on the floor (z = 0).")
            .prop("color", Color, "#b8bfcc", "Line and label colour.")
            .prop("width", Number, 0.03, "Line width, in scene units."))
            .in_view(crate::space::axes3d),
        );
        r.register(
            op(NodeType::new(
                "surface",
                "A surface z = f(x, y) in a 3D view, as a shaded mesh. Use a param in fn and tween it to reshape the surface.",
            )
            .required("fn", Function(vec!["x".into(), "y".into()]), "Height as an expression in x and y, e.g. { \"expr\": \"sin(x) * cos(y)\" }.")
            .prop("xRange", Vector(2), [-2.0, 2.0], "x extent, in 3D units.")
            .prop("yRange", Vector(2), [-2.0, 2.0], "y extent, in 3D units.")
            .prop("resolution", Vector(2), [24.0, 24.0], "Mesh cells along x and y (at most 120 each).")
            .prop("color", Color, "#58c4dd", "Surface colour (at its lowest point, with colorHigh).")
            .optional("colorHigh", Color, "If set, the colour at the highest point: the surface shades from color to it by height.")
            .optional("colors", Text, "Colours from the lowest point to the highest, separated by commas, e.g. \"#236b8e, #58c4dd, #ffd75e\"; they replace color and colorHigh.")
            .optional("checker", Color, "If set, every other cell is painted over with it (a see-through colour tints the cell).")
            .prop("mesh", Bool, true, "Draw the mesh lines.")
            .prop("shade", Bool, true, "Darken faces turned away from the light."))
            .checked(crate::space::check_surface)
            .in_view(crate::space::surface),
        );
        r.register(
            op(NodeType::new(
                "parametricSurface",
                "A surface in a 3D view given point by point: fn(u, v) -> [x, y, z] (spheres, tori, cylinders...).",
            )
            .required("fn", VecFunction(vec!["u".into(), "v".into()], 3), "The point for u and v, e.g. { \"expr\": \"[cos(u) * sin(v), sin(u) * sin(v), cos(v)]\" } for a sphere.")
            .prop("uRange", Vector(2), [0.0, std::f64::consts::TAU], "u extent.")
            .prop("vRange", Vector(2), [0.0, std::f64::consts::PI], "v extent.")
            .prop("resolution", Vector(2), [32.0, 16.0], "Mesh cells along u and v (at most 120 each).")
            .prop("color", Color, "#83c167", "Surface colour (at its lowest point, with colorHigh).")
            .optional("colorHigh", Color, "If set, the colour at the highest point: a gradient by height.")
            .optional("colors", Text, "Colours from the lowest point to the highest, separated by commas; they replace color and colorHigh.")
            .optional("checker", Color, "If set, every other cell is painted over with it (a see-through colour tints the cell).")
            .prop("mesh", Bool, true, "Draw the mesh lines.")
            .prop("shade", Bool, true, "Darken faces turned away from the light."))
            .checked(crate::space::check_surface)
            .in_view(crate::space::parametric_surface),
        );
        r.register(
            op(NodeType::new(
                "curve3d",
                "A curve in a 3D view: fn(t) -> [x, y, z] over the domain. It draws on from the start when created.",
            )
            .required("fn", VecFunction(vec!["t".into()], 3), "The point for t, e.g. { \"expr\": \"[cos(t), sin(t), t / 4]\" } for a helix.")
            .prop("domain", Vector(2), [0.0, std::f64::consts::TAU], "t extent.")
            .prop("samples", Number, 200.0, "Points along the curve (at most 4000).")
            .prop("color", Color, "#ffd75e", "Colour.")
            .prop("width", Number, 0.05, "Line width, in scene units."))
            .in_view(crate::space::curve3d),
        );
        // Solids: placed by pos, turned by rotate, shaded, optional edges.
        let solid = |t: NodeType| {
            t.prop("pos", Vector(3), [0.0, 0.0, 0.0], "Centre, in 3D units.")
                .prop("rotate", Vector(3), [0.0, 0.0, 0.0], "Turns in degrees about the x, then y, then z axis (fixed in the view), about the centre.")
                .prop("color", Color, "#58c4dd", "Colour of the faces (shaded by the view's light).")
                .prop("edges", Color, "transparent", "Colour of the edges (transparent for none).")
                .prop("edgeWidth", Number, 0.02, "Edge width, in scene units.")
                .prop("shade", Bool, true, "Shade the faces by the view's light.")
                .handle("pos")
        };
        r.register(
            op(solid(NodeType::new(
                "cube",
                "A box in a 3D view, `size` across (a cube by default). It grows from its centre while created.",
            ))
            .prop("size", Vector(3), [1.0, 1.0, 1.0], "Size along x, y and z, in 3D units."))
            .in_view(crate::solids::cube_prims),
        );
        r.register(
            op(solid(NodeType::new(
                "prism",
                "A prism in a 3D view: a regular polygon of `sides` around the z axis, `height` tall.",
            ))
            .prop("sides", Number, 6.0, "Sides of the base (3 to 64).")
            .prop("radius", Number, 1.0, "Distance from the axis to a corner of the base, in 3D units.")
            .prop("height", Number, 1.0, "Height along z, in 3D units."))
            .in_view(crate::solids::prism_prims),
        );
        r.register(
            op(solid(NodeType::new(
                "cylinder",
                "A cylinder in a 3D view around the z axis.",
            ))
            .prop("radius", Number, 1.0, "Radius, in 3D units.")
            .prop("height", Number, 1.0, "Height along z, in 3D units.")
            .prop("resolution", Number, 32.0, "Pieces around (3 to 120)."))
            .in_view(crate::solids::cylinder_prims),
        );
        r.register(
            op(solid(NodeType::new(
                "cone",
                "A cone in a 3D view around the z axis, its tip up.",
            ))
            .prop("radius", Number, 1.0, "Radius of the base, in 3D units.")
            .prop("height", Number, 1.0, "Height along z, in 3D units.")
            .prop("resolution", Number, 32.0, "Pieces around (3 to 120)."))
            .in_view(crate::solids::cone_prims),
        );
        r.register(
            op(solid(NodeType::new("sphere", "A sphere in a 3D view."))
                .prop("radius", Number, 1.0, "Radius, in 3D units.")
                .prop(
                    "resolution",
                    Number,
                    64.0,
                    "Pieces around (3 to 120): more make a smoother ball and cost more to draw.",
                ))
            .in_view(crate::solids::sphere_prims),
        );
        r.register(
            op(solid(NodeType::new(
                "polyhedron",
                "A regular polyhedron in a 3D view: tetrahedron, cube, octahedron, dodecahedron or icosahedron, its corners `radius` from its centre.",
            ))
            .prop("kind", choice(crate::solids::POLYHEDRA), "icosahedron", "Which polyhedron.")
            .prop("radius", Number, 1.0, "Distance from the centre to each corner, in 3D units."))
            .in_view(crate::solids::polyhedron_prims),
        );
        r.register(
            op(solid(NodeType::new(
                "mesh",
                "A body in a 3D view from your own points: `vertices` joined into the `faces` you list, or wrapped in their convex hull without `faces`. One that closes up convex acts as a solid (it hides what is inside it); any other is drawn face by face, seen from both sides.",
            ))
            .prop(
                "vertices",
                Numbers,
                crate::mesh::DEFAULT_VERTICES,
                "The corners, one after another: [x1, y1, z1, x2, y2, z2, ...], in 3D units from pos (at most 1000 corners). An expression or a tween moves them.",
            )
            .optional(
                "faces",
                Text,
                "Each face as the numbers of its corners (counted from 0) in order around it, with commas between faces: \"0 1 2, 0 2 3\". Without it, the convex hull of the corners (at most 64).",
            ))
            .checked(crate::mesh::check)
            .in_view(crate::mesh::prims),
        );
        r.register(
            op(NodeType::new(
                "ode3d",
                "A solution of d[x, y, z]/dt = fn(x, y, z, t) in a 3D view (the Lorenz system, say) from `start` over the times in `domain`; it draws on from the start. Expressions read it with path(t).",
            )
            .required(
                "fn",
                VecFunction(vec!["x".into(), "y".into(), "z".into(), "t".into()], 3),
                "The rate of change [dx/dt, dy/dt, dz/dt], e.g. { \"expr\": \"[10 * (y - x), x * (28 - z) - y, x * y - 8 / 3 * z]\" }.",
            )
            .prop("start", Vector(3), [1.0, 1.0, 1.0], "The state at the first time of the domain.")
            .prop("domain", Vector(2), [0.0, 10.0], "The times the curve runs over. Tween its end to draw the curve on: the time steps stay where they are.")
            .prop("dt", Number, 0.01, "Time step, fourth-order Runge-Kutta; at most 200000 steps.")
            .prop("color", Color, "#ffd75e", "Colour.")
            .prop("width", Number, 0.04, "Line width, in scene units."))
            .handle("start")
            .computed(
                "path",
                &["t"],
                3,
                "The solution at time t, on the curve's time steps (the start before the domain begins).",
                crate::ode::build,
                crate::ode::key,
            )
            .in_view(crate::space::ode3d),
        );
        r.register(
            op(NodeType::new(
                "point3d",
                "A dot in a 3D view. Text and math can attach to it.",
            ))
            .prop("pos", Vector(3), [0.0, 0.0, 0.0], "Position, in 3D units.")
            .prop("radius", Number, 0.08, "Radius, in scene units.")
            .prop("color", Color, "#ffffff", "Colour.")
            .handle("pos")
            .in_view(crate::space::point3d),
        );
        r.register(
            op(NodeType::new("line3d", "A straight line in a 3D view."))
                .prop("from", Vector(3), [0.0, 0.0, 0.0], "Start, in 3D units.")
                .prop("to", Vector(3), [1.0, 1.0, 1.0], "End, in 3D units.")
                .prop("color", Color, "#ffffff", "Colour.")
                .prop("width", Number, 0.04, "Line width, in scene units.")
                .handle("from")
                .handle("to")
                .in_view(crate::space::line3d),
        );
        r.register(
            op(NodeType::new("arrow3d", "An arrow in a 3D view, with a cone for its head (a vector from the origin by default)."))
                .prop("from", Vector(3), [0.0, 0.0, 0.0], "Tail, in 3D units.")
                .prop("to", Vector(3), [1.0, 1.0, 1.0], "Head, in 3D units.")
                .prop("color", Color, "#ffd75e", "Colour.")
                .prop("width", Number, 0.04, "Shaft width, in scene units.")
                .prop("tip", Number, 0.25, "Head length, in 3D units.")
                .handle("from")
                .handle("to")
                .in_view(crate::space::arrow3d),
        );
        r.register(
            op(NodeType::new(
                "ode",
                "A solution of the differential equation d[x, y]/dt = fn(x, y, t) from `start` over the times in `domain`, as a curve that draws on from the start. Expressions read it with path(t).",
            )
            .optional(
                "axes",
                coords_ref(),
                "If set, start and the solution are in these axes' coordinates.",
            )
            .required(
                "fn",
                VecFunction(vec!["x".into(), "y".into(), "t".into()], 2),
                "The rate of change [dx/dt, dy/dt], e.g. { \"expr\": \"[y, -sin(x)]\" } for a pendulum (x the angle, y its speed).",
            )
            .prop("start", Vector(2), [1.0, 0.0], "The state at the first time of the domain.")
            .prop("domain", Vector(2), [0.0, 10.0], "The times the curve runs over. Tween its end to draw the curve on: the time steps stay where they are.")
            .prop("dt", Number, 0.01, "Time step, fourth-order Runge-Kutta; at most 200000 steps.")
            .prop("color", Color, "#ffd75e", "Colour.")
            .prop("width", Number, 0.04, "Line width, in scene units."))
            .handle("start")
            .dashable()
            .computed(
                "path",
                &["t"],
                2,
                "The solution at time t, on the curve's time steps (the start before the domain begins).",
                crate::ode::build,
                crate::ode::key,
            )
            .shape(figures::ode),
        );
        r.register(
            op(NodeType::new(
                "image",
                "A bitmap from a PNG or JPEG file, fitted to `width` (or `height`) about `pos`. It keeps its shape in a bending group (it moves with its position). A missing file shows as a crossed box.",
            )
            .required("src", Text, "The file, relative to the scene file (the scene's folder and below).")
            .prop("pos", Vector(2), [0.0, 0.0], "Centre, in scene units.")
            .optional("width", Number, "Width in scene units; the height follows the file's shape. Default 3 when neither width nor height is set.")
            .optional("height", Number, "Height in scene units; with width too, the image fits inside the box keeping its shape."))
            .transformable()
            .attachable()
            .handle("pos")
            .rigid()
            .asset(crate::assets::AssetKind::Image)
            .draw_with(draw::draw_image),
        );
        r.register(
            op(NodeType::new(
                "svg",
                "An SVG file drawn as paths, with its own flat colours (or all in `color`), fitted to `width` (or `height`) about `pos`. Paths and basic shapes only: text, gradients, <use>, clip paths and masks are refused. A missing file shows as a crossed box.",
            )
            .required("src", Text, "The file, relative to the scene file (the scene's folder and below).")
            .prop("pos", Vector(2), [0.0, 0.0], "Centre, in scene units.")
            .optional("width", Number, "Width in scene units; the height follows the file's shape. Default 3 when neither width nor height is set.")
            .optional("height", Number, "Height in scene units; with width too, the file fits inside the box keeping its shape.")
            .optional("color", Color, "If set, every fill and stroke takes this colour (keeping its transparency). It is also the file's `currentColor` (white by default)."))
            .transformable()
            .attachable()
            .handle("pos")
            .asset(crate::assets::AssetKind::Vector)
            .draw_with(draw::draw_svg),
        );
        r.register(
            op(NodeType::new(
                "vectorField",
                "Arrows of a vector field fn(x, y) -> [vx, vy] on a grid, each drawn from its grid point; the longest fills `length` of a step, and with `colorHigh` they shade from short to long. They grow in as it is created.",
            )
            .optional(
                "axes",
                coords_ref(),
                "If set, the grid, fn and its arrows are in these axes' coordinates (and the ranges default to the axes').",
            )
            .required(
                "fn",
                VecFunction(vec!["x".into(), "y".into()], 2),
                "The vector at (x, y), e.g. { \"expr\": \"[-y, x]\" } for a rotation.",
            )
            .optional("xRange", Vector(2), "Where the grid runs in x; default the axes' range, or -7 to 7.")
            .optional("yRange", Vector(2), "Where the grid runs in y; default the axes' range, or -4 to 4.")
            .prop("step", Vector(2), [0.5, 0.5], "Grid spacing in x and y (widened to keep at most 4000 arrows).")
            .prop("length", Number, 0.85, "Length of the longest arrow, as a fraction of a step.")
            .optional("scale", Number, "If set, each arrow is its vector times this (instead of fitting the longest to `length`).")
            .prop("color", Color, "#58c4dd", "Colour (of the shortest arrows, with colorHigh).")
            .optional("colorHigh", Color, "Colour of the longest arrows; arrows in between shade from color.")
            .prop("width", Number, 0.03, "Shaft width, in scene units."))
            .draw_with(crate::fields::draw_vector_field),
        );
        r.register(
            op(NodeType::new(
                "streamLines",
                "Curves following a vector field fn(x, y) from seeds on a grid. With `window` below 1 each shows a piece of itself that slides along as `phase` goes from 0 to 1: tween `phase` to make the field flow.",
            )
            .optional(
                "axes",
                coords_ref(),
                "If set, the seeds, fn and the lines are in these axes' coordinates (and the ranges default to the axes').",
            )
            .required(
                "fn",
                VecFunction(vec!["x".into(), "y".into()], 2),
                "The velocity at (x, y), e.g. { \"expr\": \"[y, -sin(x)]\" }.",
            )
            .optional("xRange", Vector(2), "Where the lines may run in x; default the axes' range, or -7 to 7.")
            .optional("yRange", Vector(2), "Where the lines may run in y; default the axes' range, or -4 to 4.")
            .prop("step", Vector(2), [1.0, 1.0], "Spacing of the seeds in x and y (each shifted a little, so they do not line up).")
            .prop("length", Number, 4.0, "How long each line follows the field, in time units (it stops early where it leaves the ranges).")
            .prop("dt", Number, 0.1, "Time step, fourth-order Runge-Kutta.")
            .prop("window", Number, 1.0, "Fraction of each line shown at once: 1 the whole line; less, a piece that `phase` slides along it.")
            .prop("phase", Number, 0.0, "Where each piece is along its line, 0 to 1 (each line starts at its own point). Tween it to make the field flow; it wraps around.")
            .prop("fade", Bool, true, "Fade each line (or piece) towards its tail.")
            .prop("color", Color, "#58c4dd", "Colour (of the slowest parts, with colorHigh).")
            .optional("colorHigh", Color, "Colour of the fastest parts; the rest shade from color.")
            .prop("width", Number, 0.03, "Line width, in scene units."))
            .draw_with(crate::fields::draw_stream_lines),
        );
        r.register(
            op(NodeType::new(
                "trail",
                "The path another node has taken: where `target` was drawn over the last `length` frames (since this trail was created), fading towards the tail.",
            )
            .required(
                "target",
                NodeRef(None),
                "The node to follow: its position, or the middle of its from and to, as drawn (through its groups).",
            )
            .prop("length", Number, 120.0, "How many frames back the trail reaches (at most 3600).")
            .prop("step", Number, 1.0, "Frames between samples; a larger step costs less.")
            .prop("fade", Bool, true, "Fade towards the tail.")
            .prop("color", Color, "#ffd75e", "Colour.")
            .prop("width", Number, 0.04, "Line width, in scene units."))
            .traces()
            .screen_only()
            .draw_with(draw::draw_trail),
        );
        r.register(
            op(NodeType::new(
                "plane",
                "A coordinate plane: a grid of lines in scene units, larger than the frame. Put it, and what sits on it, in a group with a `matrix` or `warp` to transform it.",
            )
            .prop("xRange", Vector(2), [-16.0, 16.0], "Where the grid runs in x, in scene units (twice the default frame, so a transformed plane still fills it).")
            .prop("yRange", Vector(2), [-9.0, 9.0], "Where the grid runs in y, in scene units.")
            .prop("step", Vector(2), [1.0, 1.0], "Spacing of the grid lines in x and y.")
            .prop("faint", Number, 1.0, "Faint lines between neighbouring grid lines (0 for none).")
            .prop("color", Color, "#3f8fbf", "Grid line colour.")
            .prop("width", Number, 0.02, "Grid line width, in scene units.")
            .prop("axisColor", Color, "#ffffff", "Colour of the two lines through 0 (transparent for none).")
            .prop("axisWidth", Number, 0.035, "Width of the lines through 0, in scene units."))
            .backdrop()
            .draw_with(draw::draw_plane),
        );
        r.register(
            NodeType::new(
                "group",
                "Moves, turns, scales and fades the nodes whose `group` prop names it, as one. A default group changes nothing.",
            )
            .prop("pos", Vector(2), [0.0, 0.0], "Where the group's origin goes, in scene units: its members' coordinates are relative to it.")
            .transformable()
            .prop("opacity", Number, 1.0, "Multiplies into every member's opacity.")
            .prop(
                "matrix",
                Vector(4),
                [1.0, 0.0, 0.0, 1.0],
                "A linear map of the members' coordinates, [a, b, c, d]: x' = a x + b y, y' = c x + d y. Grids, curves and shapes bend with it; dots, arrows, vectors, angle marks and text move with their points and keep their shape.",
            )
            .optional(
                "warp",
                VecFunction(vec!["x".into(), "y".into()], 2),
                "A function bending the members' coordinates after the matrix, fn(x, y) -> [x', y'], e.g. { \"expr\": \"cmul([x, y], [x, y])\" } squares the plane as complex numbers.",
            )
            .prop(
                "bend",
                Number,
                1.0,
                "How far the matrix and warp apply: 0 not at all, 1 fully. Tween it from 0 to 1 to animate them.",
            )
            .handle("pos")
            .holds(),
        );
        r.register(
            NodeType::new(
                "group3d",
                "Moves, turns, scales and shears the members of a 3D view whose `group` prop names it, as one. A default group3d changes nothing.",
            )
            .required(
                "view",
                NodeRef(Some("view3d".into())),
                "The 3D view its members are drawn in.",
            )
            .prop("pos", Vector(3), [0.0, 0.0, 0.0], "Where the origin of the group goes, in 3D units: its members' coordinates are relative to it.")
            .prop("rotate", Vector(3), [0.0, 0.0, 0.0], "Turns in degrees about the x, then y, then z axis, about the origin of the group.")
            .prop("scale", Number, 1.0, "Sizes the members about the origin of the group.")
            .prop(
                "matrix",
                Vector(9),
                [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                "A linear map of the members' coordinates, by rows: for [a, b, c, d, e, f, g, h, i], x' = a x + b y + c z, y' = d x + e y + f z, z' = g x + h y + i z. Applied before scale, rotate and pos. Tween it to shear or stretch space.",
            )
            .prop("opacity", Number, 1.0, "Multiplies into every member's opacity.")
            .prop(
                "face",
                choice(&["plane", "camera"]),
                "plane",
                "How the 2D nodes in it stand: `plane` lays them on the group's own xy plane; `camera` keeps them upright towards the camera, at the group's origin.",
            )
            .handle("pos")
            .holds(),
        );

        // Every drawn type (and a group, for nesting) can be a group member;
        // every drawn type can be repeated. What lives in a 3D view joins
        // a group3d.
        let group_ref =
            |space: bool| NodeRef(Some(if space { "group3d" } else { "group|group3d" }.into()));
        for ty in r.types.values_mut() {
            // A 3D member with no position of its own (axes, surfaces,
            // curves) is drawn about its origin; `pos` moves it.
            if ty.geometry3d.is_some() && ty.handles.is_empty() && ty.prop_spec("pos").is_none() {
                let at = ty
                    .props
                    .iter()
                    .position(|p| p.name == "view")
                    .unwrap_or(ty.props.len());
                ty.props.insert(
                    at,
                    PropSpec {
                        name: "pos".into(),
                        ty: Vector(3),
                        default: Some(Value::Vector(vec![0.0; 3])),
                        required: false,
                        help: "Where its origin goes, in 3D units: moves the whole thing.".into(),
                    },
                );
                ty.handles.push("pos".into());
            }
            if ty.in_space() && (ty.geometry3d.is_some() || ty.holds) {
                ty.props.push(PropSpec {
                    name: "group".into(),
                    ty: group_ref(true),
                    default: None,
                    required: false,
                    help: "The group3d (of the same view) this belongs to: it moves, turns, scales, shears and fades with it, and its coordinates are relative to the group's.".into(),
                });
            } else if ty.draw.is_some() || ty.holds {
                ty.props.push(PropSpec {
                    name: "group".into(),
                    ty: group_ref(false),
                    default: None,
                    required: false,
                    help: "The group this node belongs to: it moves, turns, scales and fades with it, and its coordinates are relative to the group's. In a group3d it stands on that group's xy plane, drawn by its 3D view.".into(),
                });
            }
            if ty.draw.is_some() || ty.geometry3d.is_some() {
                ty.props.push(PropSpec {
                    name: "repeat".into(),
                    ty: Number,
                    default: None,
                    required: false,
                    help: "Draw this many copies. The node's other expressions can use i (0, 1, ...) and n (the count).".into(),
                });
            }
        }
        r
    }

    /// Add a node type, replacing any existing type of the same name.
    pub fn register(&mut self, ty: NodeType) {
        self.types.insert(ty.name.clone(), ty);
    }

    pub fn get(&self, name: &str) -> Option<&NodeType> {
        self.types.get(name)
    }

    pub fn types(&self) -> impl Iterator<Item = &NodeType> {
        self.types.values()
    }

    /// Every node type and property as plain data.
    pub fn describe(&self) -> Vec<TypeInfo> {
        self.types
            .values()
            .map(|t| TypeInfo {
                name: t.name.clone(),
                title: crate::catalogue::catalogue()
                    .entry(&t.name)
                    .map(|e| e.title.clone()),
                category: crate::catalogue::catalogue()
                    .entry(&t.name)
                    .map(|e| e.category.clone()),
                help: t.help.clone(),
                drawn: t.draw.is_some() || t.geometry3d.is_some(),
                family: t.family.map(str::to_owned),
                handles: t.handles.clone(),
                rigid: t.rigid,
                backdrop: t.backdrop,
                camera: t.camera.iter().map(|p| (*p).to_owned()).collect(),
                computed: t
                    .computed
                    .iter()
                    .map(|c| ComputedInfo {
                        name: c.name.clone(),
                        ty: format!("{}({}) -> vec{}", c.name, c.vars.join(", "), c.dim),
                        help: c.help.clone(),
                    })
                    .collect(),
                props: t
                    .props
                    .iter()
                    .map(|p| PropInfo {
                        name: p.name.clone(),
                        ty: p.ty.short_name(),
                        options: match &p.ty {
                            ValueType::Choice(options) => Some(options.clone()),
                            _ => None,
                        },
                        default: p.default.clone(),
                        required: p.required,
                        animatable: p.ty.is_numeric(),
                        help: p.help.clone(),
                        files: t.assets.iter().find(|(name, _)| *name == p.name).map(
                            |(_, kind)| kind.extensions().iter().map(|e| (*e).to_owned()).collect(),
                        ),
                    })
                    .collect(),
            })
            .collect()
    }
}

/// A node type as plain data; see [`Registry::describe`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypeInfo {
    pub name: String,
    /// What a person calls it ("Graph of a function"), from the catalogue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Where a picker files it (an id of the catalogue's categories).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub help: String,
    pub drawn: bool,
    /// Morph family: types in the same family morph into each other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// Draggable position props.
    pub handles: Vec<String>,
    /// Keeps its shape in a bending group (its handle points move).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rigid: bool,
    /// Drawn across the frame behind everything; layout checks pass over it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub backdrop: bool,
    /// The props that turn, move or zoom the camera it is; tweens of them
    /// that run together are one camera move.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub camera: Vec<String>,
    pub props: Vec<PropInfo>,
    /// Functions it computes that expressions can call (read-only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub computed: Vec<ComputedInfo>,
}

/// A computed function as plain data: `path(t) -> vec2`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComputedInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub help: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PropInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    /// The allowed words, for `choice` props.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    pub required: bool,
    /// Can be tweened and read from expressions.
    pub animatable: bool,
    pub help: String,
    /// For a prop naming a file the node draws: the extensions it takes
    /// (`["png", "jpg", "jpeg"]`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
}
