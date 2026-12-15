# Expression language

The expression language represents scalar `f64` values. Parsing preserves the
mathematical structure written by the user; optimization is performed by later
simplification and runtime-compilation passes.

The compiled solver-evaluation lifecycle is documented separately in
[RUNTIME.md](RUNTIME.md).

## Values and names

- Decimal numbers may contain a fractional part and a base-10 exponent, for
  example `12`, `1.5`, and `2e-3`.
- Parameter names begin with an ASCII letter and continue with ASCII letters,
  digits, or underscores.
- Parameter references use their bare name, for example `width`.
- Application variables are `$t`, `$x`, `$y`, and `$z`.
- Built-in constants use uppercase names and cannot be used as parameter names.
  Mathematical constants are `PI`, `TAU`, and `E`.
- Names and function calls are case-sensitive.

Non-line-breaking whitespace is allowed between ordinary tokens. Expressions
are single-line: carriage returns, line feeds, vertical/form feeds, next-line,
and Unicode line/paragraph separators are rejected. The `$` and its variable
name must be adjacent. Implicit multiplication is not supported: write
`2 * PI`, not `2 PI`.

## Operators

From lowest to highest precedence:

| Operators | Associativity |
| --- | --- |
| `+`, `-` | Left |
| `*`, `/` | Left |
| Unary `+`, unary `-` | Prefix |
| `^` | Right |

Exponentiation binds more tightly than a leading sign, so `-2^2` means
`-(2^2)`. A signed exponent is valid, so `2^-2` means `2^(-2)`.
Parentheses override precedence.

## Complexity limits

Expression source is limited to 65,536 UTF-8 bytes (64 KiB). This is checked
before token allocation; longer input is rejected with a structured lexer
error. Within that source limit, the public parser accepts at most 4,096 AST
nodes and an AST/grammar nesting depth of at most 256, with a leaf/root counted
as depth one. Redundant parentheses and prefix operators count toward the
grammar depth even when they do not add an AST node. These limits bound the
recursive work contributed by each parsed expression; the Engine separately
bounds parameter-graph depth, combined AST/parameter traversal depth, and
expanded-expression size. Inputs over an AST limit are rejected with a
structured parser error.

Programmatically constructed `AstNode` values do not pass through this trusted
parser boundary and must respect equivalent limits before being given to those
recursive passes.

## Functions

Arguments are comma-separated expressions. Whitespace between a function name
and its opening parenthesis is allowed.

- Trigonometric: `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`
- Hyperbolic: `sinh`, `cosh`, `tanh`, `asinh`, `acosh`, `atanh`
- Exponential and logarithmic: `exp`, `exp2`, `ln`, `log2`, `log10`, `log`
- Numeric: `abs`, `sqrt`, `cbrt`, `floor`, `ceil`, `round`, `trunc`, `fract`,
  `signum`
- Two-argument numeric: `min`, `max`, `hypot`, `pow`

`atan2(y, x)` follows the Rust `f64::atan2` argument order. `log(value, base)`
computes a logarithm in an arbitrary base.

## Electromagnetic constants

The following constants use SI units and the central values from the 2022
CODATA adjustment:

| Name | Quantity | Value | SI unit |
| --- | --- | ---: | --- |
| `C_0` | Speed of light in vacuum | `299792458` (exact) | m/s |
| `EPSILON_0` | Vacuum electric permittivity | `8.8541878188e-12` | F/m |
| `MU_0` | Vacuum magnetic permeability | `1.25663706127e-6` | N/A² |
| `Z_0` | Characteristic impedance of vacuum | `376.730313412` | Ω |

`MU_0`, `EPSILON_0`, and `Z_0` are not exact constants in the current SI.
Their listed values have a relative standard uncertainty of approximately
`1.6e-10`. Values are from the
[NIST 2022 CODATA adjustment](https://physics.nist.gov/cuu/pdf/all.pdf).

A bare function name remains a valid parameter name. For example, `sin + 1`
references a parameter named `sin`, while `sin(x)` is a function call.

## Numerical behavior

All expression values and application-variable inputs must be finite `f64`
values. Numeric literals that overflow are rejected during parsing. Division by
zero, arithmetic overflow, and out-of-domain function calls are evaluation
errors as soon as they produce a non-finite intermediate result. Underflow to
zero is allowed because zero is finite.

The infix `base ^ exponent` and function-call `pow(base, exponent)` forms use
the same checked power operation. Two exponent values have canonical
implementations, selected by exact `f64` equality after their arguments are
evaluated:

- An exponent exactly equal to `2.0` is evaluated as `base * base`.
- An exponent exactly equal to `-1.0` is evaluated as `1.0 / base`.
- Every other exponent uses the ordinary `f64` power operation.

Multiplication or reciprocal can round differently from a direct floating-point
power call, including in the last result bits. The special cases above are
therefore part of the language semantics, not merely optimizations, and make
`^` and `pow()` agree exactly. Either signed zero raised to `-1.0` is a
division-by-zero error. A nonzero reciprocal that overflows is an inverse error;
an overflowing square or invalid/non-finite general power is a power-operation
error. Power underflow to zero remains valid.

The expression engine enforces numerical validity, not the physical constraints
of individual properties. For example, `-1` is a valid finite expression value,
but a geometry length or a particular material property may reject it at the
application layer.

Unresolved parameters, dependency cycles, invalid syntax, unknown functions,
and incorrect function argument counts are also reported as errors.

The parser does not optimize expressions. For example, `x^-1` is parsed as
exponentiation. The simplifier may subsequently lower it to an inverse operation.

## Simplification

Simplification uses the same checked numerical operations as Engine evaluation.
Built-in constants, constant arithmetic, and constant function calls are folded
only when they produce a finite value; otherwise simplification returns the same
structured numerical error.

The symbolic rules currently remove subtraction by positive zero, multiplication
or division by one, and exponentiation by one. Powers with exponent `-1` are
lowered to inverse operations. Addition by zero is intentionally retained because
`-0.0 + 0.0` changes the sign bit, while the Engine treats signed-zero changes as
observable when comparing cached results.

## Dependency classification

Dependency analysis follows parameter references transitively without evaluating
the expression. It records individual `$t`, `$x`, `$y`, and `$z` dependencies and
classifies an expression as:

- Constant: no application-variable dependencies
- Time: `$t` only
- Space: one or more of `$x`, `$y`, and `$z`, but not `$t`
- Space-time: `$t` and at least one spatial variable

Invalid syntax, unresolved parameters, and dependency cycles prevent complete
classification and are returned as dependency-analysis errors.
