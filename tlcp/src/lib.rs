mod ast;
mod value;
#[allow(dead_code)]
mod lexer;
mod common;
mod parser;

#[macro_use] extern crate lalrpop_util;

lalrpop_mod!(expr_parser);

// FUTURE: rename this crate to tlcp-internal, have a separate more stable tlcp crate which is less
// sensitive to internals (thus you see ParsedExpr rather than Expr, etc).
pub use crate::ast::{Expr, ExprAnnotation, Term};

use std::borrow::{Borrow, Cow};
use std::cell::RefCell;
use std::error::Error;
use std::fmt::Debug;
use std::rc::Rc;
use serde::{Deserialize, Serialize};
use crate::ast::ExprBuilder;
use crate::parser::Lines;
use crate::value::Bindings;

pub struct Parser(expr_parser::ExprParser);

impl Parser {
    pub fn new() -> Self {
        Self(expr_parser::ExprParser::new())
    }

    pub fn parse<'input>(&self, input: &'input str)
                         -> Result<ParsedExpr, impl Error + 'input> {
        self.parse_internal(input).map(|expr| ParsedExpr(expr))
    }

    pub fn parse_internal<'input>(&self, input: &'input str) -> Result<Expr, impl Error + 'input> {
        let lines = Lines::for_str(input);
        self.0.parse(&mut ExprBuilder::default(), input.borrow())
            .map_err(|e| e.map_location(|loc| lines.convert_loc(loc)))
    }
}

#[derive(Eq, PartialEq, Clone, Debug, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Identifier(String);

impl Identifier {
    #[inline]
    pub fn name(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Eq, PartialEq, Clone, Debug)]
pub enum ExpectedType {
    Exact(TypeExpr),
    Description(Cow<'static, str>),
}

#[derive(Eq, PartialEq, Clone, Debug)]
pub enum TypeError {
    UndefinedIdentifier(Identifier),
    RedefinedIdentifier(Identifier),
    TypeMismatch{expected: ExpectedType, actual: TypeExpr},
}

// None indicates 'exception type' - i.e. exceptions prevent the type from being knowable
pub type TypeCheckResult = Result<Option<TypeExpr>, TypeError>;

#[derive(Debug, Clone)]
pub struct ParsedExpr(Expr);

fn unwrap_or_clone<T: Clone>(rc: Rc<T>) -> T {
    Rc::try_unwrap(rc).unwrap_or_else(|rc| rc.as_ref().clone())
}

impl ParsedExpr {
    pub fn compute_type(&self) -> TypeCheckResult {
        self.0.compute_type()
    }

    pub fn evaluate(&self) -> ExprValue {
        let mut bindings = Bindings::new();
        bindings.insert(Identifier("#arg".into()), Value::Option(None).into());
        unwrap_or_clone(self.0.evaluate_impl(&mut bindings))
    }

    pub fn evaluate_arg(&self, arg: u64) -> ExprValue {
        let mut bindings = Bindings::new();
        bindings.insert(Identifier("#arg".into()), Value::Option(Some(Value::Nat(arg).into())).into());
        unwrap_or_clone(self.0.evaluate_impl(&mut bindings))
    }

    pub fn evaluate_with_bindings<'expr>(&'expr self, mut bindings: Bindings<'expr, ExprAnnotation>) -> ExprValue {
        unwrap_or_clone(self.0.evaluate_impl(&mut bindings))
    }
}

// Expect this trait to become more complex soon...
pub trait Annotation: Clone + Debug {}

#[derive(Clone)]
pub struct Unary<'expr, A: Annotation> {
    pub(crate) var: &'expr Identifier,
    pub(crate) term: &'expr Term<A>,
    pub(crate) bindings: Bindings<'expr, A>,
}

#[derive(Clone, Default)]
pub enum Value<'expr, A: Annotation> {
    Nat(u64),
    Option(Option<Box<Value<'expr, A>>>),
    Ref(Rc<RefCell<Value<'expr, A>>>),
    #[default]
    Unit,
    Unary(Unary<'expr, A>),
    Exception,
}

pub type ExprValue<'expr> = Value<'expr, ExprAnnotation>;

impl<'expr, A: Annotation> Value<'expr, A> {
    #[inline]
    pub fn is_exception(&self) -> bool {
        match self {
            Self::Exception => true,
            _ => false,
        }
    }
}

#[derive(Eq, PartialEq, Clone, Debug, Hash, Serialize, Deserialize)]
pub enum TypeExpr {
    Nat,
    Option(Box<TypeExpr>),
    Ref(Box<TypeExpr>),
    Unit,
    Unary{input: Box<TypeExpr>, output: Box<TypeExpr>},  // (input -> output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn basic_framework(input: &str, expected_type: Option<TypeExpr>,
                 value_matcher: impl FnOnce(&ExprValue) -> bool, print: bool) {
        let result = Parser::new().parse(input).unwrap();
        let t = result.compute_type().unwrap();
        if print {
            match &t {
                Some(t) => println!("{t}"),
                None => println!("-Exception Type-"),
            }
        }
        assert_eq!(t, expected_type);
        let v = result.evaluate();
        if print {
            println!("{v}");
        }
        assert!(value_matcher(&v), "Unexpected value {v:?}");
    }

    #[test]
    fn simple_parse() {
        basic_framework(
            "(ifz (++ 0) (SOME ()) (NONE Unit))",
            Some(TypeExpr::Option(Box::new(TypeExpr::Unit))),
            |v| match v {
                Value::Option(None) => true,
                _ => false,
            },
            false
        );
    }

    #[test]
    fn parse_bindings() {
        basic_framework(
            "[and: ((Option Unit) -> ((Option Unit) -> (Option Unit))) <-
                 {a: (Option Unit) . (| ($ (? a) {b: (Option Unit) . b}) {b: (Option Unit) . (NONE Unit)})}
                [not: ((Option Unit) -> (Option Unit)) <-
                 {x: (Option Unit) . (| ($ (? x) (NONE Unit)) (SOME ()))}
                [or: ((Option Unit) -> ((Option Unit) -> (Option Unit))) <-
                 {a: (Option Unit) . {b: (Option Unit) . (not ((and (not a)) (not b)))}}
                ((or (SOME ())) (NONE Unit))
              ]]]",
            Some(TypeExpr::Option(Box::new(TypeExpr::Unit))),
            |v| match v {
                Value::Option(Some(bx)) => match bx.as_ref() {Value::Unit => true, _ => false},
                _ => false,
            },
            false
        );
    }

    #[test]
    fn exception_ops() {
        // When we have a sequence of ops it's tempting to allow an exception to short circuit,
        // but make sure that we don't include a catch.
        basic_framework(
            "(| (++ :-/) 0)",
            Some(TypeExpr::Nat),
            |v| match v {
                Value::Nat(0) => true,
                _ => false,
            },
            true
        )
    }

    #[test]
    fn type_of_catch_with_bindings() {
        basic_framework(
            "[a: Nat <- 0 (| 0 a)]",
            Some(TypeExpr::Nat),
            |v| match v {
                Value::Nat(0) => true,
                _ => false,
            },
            false
        )
    }

    #[test]
    fn debug_self_ref_unary() {
        let input = "[rf: (Ref (Unit -> Unit)) <- (ref {u: Unit . u})
                           ($ (:= rf {u: Unit . ((! rf) u)}) () (! rf))
                           ]";
        let result = Parser::new().parse(input).unwrap();
        result.compute_type().unwrap();
        format!("{:?}", result.evaluate());
    }

    // TODO: test case for exceptions with apply (not evaluating arg if fn expression has exception,
    // not trying to pass exception in as arg, correctly restoring bingins in case of exception
    // use super::*;

    // #[test]
    // fn it_works() {
    //     let result = add(2, 2);
    //     assert_eq!(result, 4);
    // }
}
