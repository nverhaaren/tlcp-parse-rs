use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{write, Display, Formatter};
use std::rc::Rc;
use pyo3::exceptions::PyRuntimeError;
use pyo3::IntoPyObject;
use pyo3::prelude::*;

use tlcp_core::{Annotation, ExprValue, Identifier, ParsedExpr, Value};

/// Smoke-test entry point: returns whether the TLCP parser accepts `input`.
/// Replace with real bindings as the Python surface grows.
#[pyfunction]
fn _smoke_parse_ok(input: &str) -> bool {
    tlcp_core::Parser::new().parse(input).is_ok()
}

#[pyclass(unsendable, name="Expr")]
#[derive(Debug, Clone)]
struct PyExpr(ParsedExpr);

#[pyclass(name="Value", subclass, frozen, module="tlcp")]
#[derive(Debug, Clone)]
struct PyValue {}

#[pyclass(name="Nat", extends=PyValue, str, frozen, module="tlcp")]
#[derive(Debug, Clone)]
struct PyNat {
    #[pyo3(get)]
    val: u64
}

impl Display for PyNat {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "{}", self.val)
    }
}

#[pyclass(name="Option", extends=PyValue, frozen, str, module="tlcp")]
#[derive(Debug, Clone)]
struct PyOption {
    #[pyo3(get)]
    inner: Option<DetachedValue>
}

impl Display for PyOption {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        if let Some(inner) = &self.inner {
            write!(f, "(SOME {})", inner)
        } else {
            write!(f, "NONE")
        }
    }
}

#[pyclass(name="Ref", extends=PyValue, frozen, str, module="tlcp")]
#[derive(Debug, Clone)]
struct PyRef {
    #[pyo3(get)]
    inner: DetachedValue
}

impl Display for PyRef {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "(ref {})", self.inner)
    }
}

#[pyclass(name="Unit", extends=PyValue, frozen, str, module="tlcp")]
#[derive(Debug, Clone)]
struct PyUnit {}

impl Display for PyUnit {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "()")
    }
}

#[pyclass(name="TlcpException", extends=PyValue, frozen, str, module="tlcp")]
#[derive(Debug, Clone)]
struct PyException {}

impl Display for PyException {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, ":-/")
    }
}

#[pyclass(name="Unary", extends=PyValue, frozen, str, module="tlcp")]
#[derive(Debug, Clone)]
struct PyUnary {}

impl Display for PyUnary {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "{{[unary function]}}")
    }
}

#[derive(Debug, Clone)]
enum DetachedValue {
    Nat(u64),
    Option(Option<Box<DetachedValue>>),
    Ref(Box<DetachedValue>),
    Unit,
    Exception,
    Unary(),  // TODO on unary: for now keep this lightweight, but possible interesting ideas here
                 // e.g. viewing, modifying bindings, performance consideration, evaluating a unary
                 // even constructing values or expressions from Python
}

impl Display for DetachedValue {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        match self {
            DetachedValue::Nat(nat) => write!(f, "{}", nat),
            DetachedValue::Option(option) => {
                if let Some(val) = option {
                    write!(f, "(SOME {val})")
                } else {
                    write!(f, "NONE")
                }
            },
            DetachedValue::Ref(reference) => write!(f, "(ref {reference})"),
            DetachedValue::Unit => write!(f, "()"),
            DetachedValue::Exception => write!(f, ":-/"),
            DetachedValue::Unary() => write!(f, "{{[unary function]}}"),
        }
    }
}

impl<'py> IntoPyObject<'py> for DetachedValue {
    type Target = PyAny;
    type Output = Bound<'py, PyAny>;
    type Error = PyErr;

    fn into_pyobject(self, py: Python<'py>) -> Result<Self::Output, Self::Error> {
        let base = PyClassInitializer::from(PyValue {});
        match self {
            Self::Nat(val) => Ok(Bound::new(py, base.add_subclass(PyNat {val}))?.cast_into()?),
            Self::Option(option) => Ok(Bound::new(py, base.add_subclass(PyOption {
                inner: option.map(|v| *v)
            }))?.cast_into()?),
            Self::Ref(inner) => Ok(Bound::new(py, base.add_subclass(PyRef {
                inner: *inner
            }))?.cast_into()?),
            Self::Unit => Ok(Bound::new(py, base.add_subclass(PyUnit {}))?.cast_into()?),
            Self::Exception => Ok(Bound::new(py, base.add_subclass(PyException {}))?.cast_into()?),
            Self::Unary() => Ok(Bound::new(py, base.add_subclass(PyUnary {}))?.cast_into()?),
        }
    }
}

impl<'expr, A: Annotation> From<Value<'expr, A>> for DetachedValue {
    fn from(value: Value<'expr, A>) -> Self {
        match value {
            Value::Nat(val) => DetachedValue::Nat(val),
            Value::Option(val) => DetachedValue::Option(
                val.map(|v| Box::new(DetachedValue::from(*v)))
            ),
            Value::Ref(val) => DetachedValue::Ref(
                Box::new(DetachedValue::from(val.borrow().clone()))
            ),
            Value::Unit => DetachedValue::Unit,
            Value::Exception => DetachedValue::Exception,
            Value::Unary(_) => DetachedValue::Unary(),
        }
    }
}

#[pymethods]
impl PyExpr {
    fn evaluate(&self) -> PyResult<DetachedValue> {
        self.0.compute_type().map_err(|e| PyRuntimeError::new_err(format!("{}", e)))?;
        Ok(self.0.evaluate().into())
    }
}

#[pyfunction]
fn parse(input: &str) -> PyResult<PyExpr> {
    tlcp_core::Parser::new().parse(input)
        .map_err(|e| PyRuntimeError::new_err(e.to_string()).into())
        .map(|x| PyExpr(x))
}


#[pymodule]
fn tlcp(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_function(wrap_pyfunction!(_smoke_parse_ok, m)?)?;
    m.add_function(wrap_pyfunction!(parse, m)?)?;
    m.add_class::<PyValue>()?;
    m.add_class::<PyNat>()?;
    m.add_class::<PyOption>()?;
    m.add_class::<PyRef>()?;
    m.add_class::<PyUnit>()?;
    m.add_class::<PyException>()?;
    m.add_class::<PyUnary>()?;
    Ok(())
}
