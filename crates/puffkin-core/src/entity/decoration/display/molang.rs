//! Runs the scripts and bones of the pack like a Bedrock client, for tests.

use std::collections::HashMap;

use puffkin_protocol::bedrock::client::set_actor_data::PropertySyncData;
use puffkin_util::math::vector3::Vector3;
use serde_json::Value;

use super::actor::{FLOATS, INTS};

const PIXELS: f64 = 16.0;

macro_rules! pack_json {
    ($path:literal) => {
        serde_json::from_str::<Value>(include_str!(concat!(
            "../../../../../../assets/bedrock/puffkin_pack/",
            $path
        )))
        .unwrap()
    };
}

/// A move after a turn and scale.
#[derive(Clone, Copy, Debug)]
pub struct Matrix {
    pub columns: [Vector3<f64>; 3],
    pub translation: Vector3<f64>,
}

impl Matrix {
    pub fn translate(x: f64, y: f64, z: f64) -> Self {
        Self {
            translation: Vector3::new(x, y, z),
            ..Self::scale(1.0, 1.0, 1.0)
        }
    }

    pub fn scale(x: f64, y: f64, z: f64) -> Self {
        Self {
            columns: [
                Vector3::new(x, 0.0, 0.0),
                Vector3::new(0.0, y, 0.0),
                Vector3::new(0.0, 0.0, z),
            ],
            translation: Vector3::default(),
        }
    }

    pub fn rotate_x(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut turned = Self::scale(1.0, cos, cos);
        turned.columns[1].z = sin;
        turned.columns[2].y = -sin;
        turned
    }

    pub fn rotate_y(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut turned = Self::scale(cos, 1.0, cos);
        turned.columns[0].z = -sin;
        turned.columns[2].x = sin;
        turned
    }

    pub fn rotate_z(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut turned = Self::scale(cos, cos, 1.0);
        turned.columns[0].y = sin;
        turned.columns[1].x = -sin;
        turned
    }

    fn turn(&self, vector: Vector3<f64>) -> Vector3<f64> {
        let [x, y, z] = self.columns;
        x * vector.x + y * vector.y + z * vector.z
    }

    pub fn apply(&self, point: Vector3<f64>) -> Vector3<f64> {
        self.turn(point) + self.translation
    }

    pub fn then(&self, inner: &Self) -> Self {
        Self {
            columns: inner.columns.map(|column| self.turn(column)),
            translation: self.apply(inner.translation),
        }
    }
}

enum Expression {
    Number(f32),
    Text(String),
    Variable(String),
    Call(String, Vec<Self>),
    Not(Box<Self>),
    Binary(&'static str, Box<[Self; 2]>),
    Choice(Box<[Self; 3]>),
}

/// The operators from those that bind least to those that bind most.
const OPERATORS: [&[&str]; 6] = [
    &["||"],
    &["&&"],
    &["==", "!="],
    &["<=", ">=", "<", ">"],
    &["+", "-"],
    &["*", "/"],
];

struct Parser<'a>(&'a str);

impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        self.0 = self.0.trim_start();
        let rest = self.0.strip_prefix(token);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn expect(&mut self, token: &str) {
        assert!(self.take(token), "expected {token} before {}", self.0);
    }

    fn take_while(&mut self, matches: impl Fn(char) -> bool) -> String {
        self.0 = self.0.trim_start();
        let end = self.0.find(|c| !matches(c)).unwrap_or(self.0.len());
        let (taken, rest) = self.0.split_at(end);
        self.0 = rest;
        taken.to_owned()
    }

    fn expression(&mut self) -> Expression {
        let condition = self.binary(0);
        if !self.take("?") {
            return condition;
        }
        let then = self.expression();
        self.expect(":");
        Expression::Choice(Box::new([condition, then, self.expression()]))
    }

    fn binary(&mut self, level: usize) -> Expression {
        let Some(operators) = OPERATORS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1);
        while let Some(operator) = operators.iter().find(|operator| self.take(operator)) {
            left = Expression::Binary(operator, Box::new([left, self.binary(level + 1)]));
        }
        left
    }

    fn unary(&mut self) -> Expression {
        if self.take("-") {
            let zero = Expression::Number(0.0);
            Expression::Binary("-", Box::new([zero, self.unary()]))
        } else if self.take("!") {
            Expression::Not(Box::new(self.unary()))
        } else if self.take("(") {
            let inner = self.expression();
            self.expect(")");
            inner
        } else if self.take("'") {
            let text = self.take_while(|c| c != '\'');
            self.expect("'");
            Expression::Text(text)
        } else if self
            .0
            .trim_start()
            .starts_with(|c: char| c.is_ascii_digit())
        {
            let number = self.take_while(|c| c.is_ascii_digit() || c == '.');
            Expression::Number(number.parse().unwrap())
        } else {
            let name = self.take_while(|c| c.is_ascii_alphanumeric() || "_.".contains(c));
            assert!(!name.is_empty(), "unexpected {}", self.0);
            if name.starts_with("variable.") {
                return Expression::Variable(name);
            }
            let mut arguments = Vec::new();
            if self.take("(") {
                arguments.push(self.expression());
                while self.take(",") {
                    arguments.push(self.expression());
                }
                self.expect(")");
            }
            Expression::Call(name, arguments)
        }
    }
}

fn parse(value: &Value) -> Expression {
    let Some(text) = value.as_str() else {
        return Expression::Number(value.as_f64().unwrap() as f32);
    };
    let mut parser = Parser(text);
    let expression = parser.expression();
    assert_eq!(parser.0, "", "in {text}");
    expression
}

/// Statements like `variable.x = 1; variable.y = 2;`
fn parse_script(value: &Value) -> Vec<(String, Expression)> {
    let mut script = Vec::new();
    for line in value.as_array().unwrap() {
        let mut parser = Parser(line.as_str().unwrap());
        while !parser.0.is_empty() {
            let name = parser.take_while(|c| c.is_ascii_alphanumeric() || "_.".contains(c));
            assert!(name.starts_with("variable."), "{name}");
            parser.expect("=");
            script.push((name, parser.expression()));
            parser.expect(";");
        }
    }
    script
}

struct Bone {
    position: [Expression; 3],
    rotation: [Expression; 3],
    scale: [Expression; 3],
}

pub struct BedrockClient {
    pre_animation: Vec<(String, Expression)>,
    hide_held_items: Expression,
    /// Each hangs on the one before it, and the last one holds the item.
    bones: Vec<Bone>,
    properties: HashMap<&'static str, f32>,
    variables: HashMap<String, f32>,
    delta_time: f32,
    /// Pitch and yaw.
    pub camera_rotation: [f32; 2],
    pub distance: f32,
}

impl BedrockClient {
    pub fn new() -> Self {
        let entity = pack_json!("entity/display.entity.json");
        let scripts = &entity["minecraft:client_entity"]["description"]["scripts"];
        let geometry = pack_json!("models/entity/display.geo.json");
        let animation = pack_json!("animations/display.animation.json");
        let animated = &animation["animations"]["animation.puffkin.display.pose"]["bones"];

        let mut parent = Value::Null;
        let mut bones = Vec::new();
        for bone in geometry["minecraft:geometry"][0]["bones"]
            .as_array()
            .unwrap()
        {
            assert_eq!(bone["parent"], parent, "the bones are not a chain");
            assert_eq!(bone["pivot"], serde_json::json!([0, 0, 0]));
            parent = bone["name"].clone();
            let animated = &animated[parent.as_str().unwrap()];
            let channel = |name: &str, default: f32| match &animated[name] {
                Value::Null => [0; 3].map(|_| Expression::Number(default)),
                Value::Array(axes) => [0, 1, 2].map(|axis| parse(&axes[axis])),
                all => [0; 3].map(|_| parse(all)),
            };
            bones.push(Bone {
                position: channel("position", 0.0),
                rotation: channel("rotation", 0.0),
                scale: channel("scale", 1.0),
            });
        }
        assert_eq!(parent, "rightItem");

        let mut client = Self {
            pre_animation: parse_script(&scripts["pre_animation"]),
            hide_held_items: parse(&scripts["hide_held_items"]),
            bones,
            properties: HashMap::new(),
            variables: HashMap::new(),
            delta_time: 0.0,
            camera_rotation: [0.0; 2],
            distance: 0.0,
        };
        client.run(&parse_script(&scripts["initialize"]));
        client
    }

    pub fn set_properties(&mut self, properties: &PropertySyncData) {
        for (index, value) in &properties.float_entries_list {
            self.properties.insert(FLOATS[*index as usize], *value);
        }
        for (index, value) in &properties.int_entries_list {
            let name = INTS[*index as usize - FLOATS.len()];
            self.properties.insert(name, *value as f32);
        }
    }

    /// Draws the next frame.
    pub fn draw(&mut self, ticks: f32) {
        self.delta_time = ticks / 20.0;
        let script = std::mem::take(&mut self.pre_animation);
        self.run(&script);
        self.pre_animation = script;
    }

    pub fn is_visible(&self) -> bool {
        self.evaluate(&self.hide_held_items) == 0.0
    }

    /// How the bones move what the actor holds, in blocks and the directions of the world.
    pub fn bones(&self) -> Matrix {
        let values =
            |axes: &[Expression; 3]| [0, 1, 2].map(|axis| f64::from(self.evaluate(&axes[axis])));
        let still = Matrix::scale(1.0, 1.0, 1.0);
        self.bones.iter().fold(still, |parent, bone| {
            let [x, y, z] = values(&bone.position);
            let [pitch, yaw, roll] = values(&bone.rotation);
            let [scale_x, scale_y, scale_z] = values(&bone.scale);
            parent
                .then(&Matrix::translate(x / PIXELS, y / PIXELS, -z / PIXELS))
                .then(&Matrix::rotate_z(-roll))
                .then(&Matrix::rotate_y(-yaw))
                .then(&Matrix::rotate_x(pitch))
                .then(&Matrix::scale(scale_x, scale_y, scale_z))
        })
    }

    fn run(&mut self, script: &[(String, Expression)]) {
        for (name, expression) in script {
            let value = self.evaluate(expression);
            assert!(value.is_finite(), "{name} is {value}");
            if let Some(variable) = self.variables.get_mut(name) {
                *variable = value;
            } else {
                self.variables.insert(name.clone(), value);
            }
        }
    }

    fn evaluate(&self, expression: &Expression) -> f32 {
        match expression {
            Expression::Number(value) => *value,
            Expression::Text(text) => panic!("{text} is no number"),
            Expression::Variable(name) => *self
                .variables
                .get(name)
                .unwrap_or_else(|| panic!("{name} is not set")),
            Expression::Not(value) => f32::from(self.evaluate(value) == 0.0),
            Expression::Binary(operator, sides) => {
                let [left, right] = [0, 1].map(|side| self.evaluate(&sides[side]));
                match *operator {
                    "||" => f32::from(left != 0.0 || right != 0.0),
                    "&&" => f32::from(left != 0.0 && right != 0.0),
                    "==" => f32::from(left == right),
                    "!=" => f32::from(left != right),
                    "<=" => f32::from(left <= right),
                    ">=" => f32::from(left >= right),
                    "<" => f32::from(left < right),
                    ">" => f32::from(left > right),
                    "+" => left + right,
                    "-" => left - right,
                    "*" => left * right,
                    _ => left / right,
                }
            }
            Expression::Choice(parts) => {
                let [condition, then, otherwise] = &**parts;
                self.evaluate(if self.evaluate(condition) == 0.0 {
                    otherwise
                } else {
                    then
                })
            }
            Expression::Call(name, arguments) => self.call(name, arguments),
        }
    }

    fn call(&self, name: &str, arguments: &[Expression]) -> f32 {
        let value = |index: usize| self.evaluate(&arguments[index]);
        match name {
            "query.property" => {
                let Expression::Text(name) = &arguments[0] else {
                    panic!("a property without a name");
                };
                self.properties[name.as_str()]
            }
            "query.delta_time" => self.delta_time,
            "query.distance_from_camera" => self.distance,
            "query.camera_rotation" => self.camera_rotation[value(0) as usize],
            "math.abs" => value(0).abs(),
            "math.sqrt" => value(0).sqrt(),
            "math.max" => value(0).max(value(1)),
            "math.mod" => value(0) % value(1),
            "math.clamp" => value(0).clamp(value(1), value(2)),
            "math.lerp" => value(0) + (value(1) - value(0)) * value(2),
            "math.sin" => value(0).to_radians().sin(),
            "math.cos" => value(0).to_radians().cos(),
            "math.atan2" => value(0).atan2(value(1)).to_degrees(),
            "math.min_angle" => {
                let turned = (value(0) + 180.0).rem_euclid(360.0);
                turned - 180.0
            }
            _ => panic!("unknown function {name}"),
        }
    }
}
