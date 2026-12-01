use core::f64::consts;

use crate::{buffer, exponentiate, truncated_modulo};

#[derive(Clone, Copy)]
pub(crate) enum Operation {
	Unary(fn(f64) -> f64),
	Binary(fn(f64, f64) -> f64),
}

use Operation::{Binary, Unary};

const METHODS: &[(&str, Operation)] = &[
	("abs", Unary(f64::abs)),
	("acos", Unary(libm::acos)),
	("acosh", Unary(libm::acosh)),
	("asin", Unary(libm::asin)),
	("asinh", Unary(libm::asinh)),
	("atan", Unary(libm::atan)),
	("atan2", Binary(libm::atan2)),
	("atanh", Unary(libm::atanh)),
	("cbrt", Unary(libm::cbrt)),
	("ceil", Unary(libm::ceil)),
	(
		"clz32",
		Unary(|x| f64::from(truncated_modulo(x, 32).leading_zeros())),
	),
	("cos", Unary(libm::cos)),
	("cosh", Unary(libm::cosh)),
	("exp", Unary(libm::exp)),
	("expm1", Unary(libm::expm1)),
	("f16round", Unary(buffer::f16_round)),
	("floor", Unary(libm::floor)),
	("fround", Unary(|x| f64::from(x as f32))),
	("imul", Binary(imul)),
	("log", Unary(libm::log)),
	("log1p", Unary(libm::log1p)),
	("log2", Unary(libm::log2)),
	("log10", Unary(libm::log10)),
	("pow", Binary(exponentiate)),
	("round", Unary(round)),
	("sign", Unary(sign)),
	("sin", Unary(libm::sin)),
	("sinh", Unary(libm::sinh)),
	("sqrt", Unary(libm::sqrt)),
	("tan", Unary(libm::tan)),
	("tanh", Unary(libm::tanh)),
	("trunc", Unary(libm::trunc)),
];

pub(crate) fn lookup(name: &[u8]) -> Option<u8> {
	METHODS
		.iter()
		.position(|(word, _)| word.as_bytes() == name)
		.map(|id| id as u8)
}

pub(crate) fn method(id: u8) -> Option<(&'static str, Operation)> {
	METHODS.get(usize::from(id)).copied()
}

pub(crate) fn constant(name: &[u8]) -> Option<f64> {
	Some(match name {
		b"E" => consts::E,
		b"LN10" => consts::LN_10,
		b"LN2" => consts::LN_2,
		b"LOG10E" => consts::LOG10_E,
		b"LOG2E" => consts::LOG2_E,
		b"PI" => consts::PI,
		b"SQRT1_2" => consts::FRAC_1_SQRT_2,
		b"SQRT2" => consts::SQRT_2,
		_ => return None,
	})
}

fn imul(x: f64, y: f64) -> f64 {
	f64::from(
		truncated_modulo(x, 32).wrapping_mul(truncated_modulo(y, 32)) as i32,
	)
}

fn round(x: f64) -> f64 {
	if !x.is_finite() || x == 0.0 {
		return x;
	}
	if (-0.5..0.0).contains(&x) {
		return -0.0;
	}
	let floor = libm::floor(x);
	if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

fn sign(x: f64) -> f64 {
	if x == 0.0 || x.is_nan() {
		x
	} else {
		1.0f64.copysign(x)
	}
}
