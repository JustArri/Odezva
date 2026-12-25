use super::{
    Instruction, Program, Register, RuntimeBuildErrorKind, RuntimeEntry, RuntimeId,
    bytecode::LookupTable,
};
use crate::expressions::{
    CopyIndex, ExpressionId, ParameterId, ParameterReference, Real,
    ast::{AstNode, Atom, BinOpKind, Column, Lookup, MathFunction, UnaryOpKind, VarKind},
    engine::{DependencyClass, DependencyError, Engine, EngineError},
    numeric::check_key_column,
    simplifier::simplify,
};
use std::collections::HashMap;

pub(super) struct RuntimeBuild {
    pub(super) entries: Vec<RuntimeEntry>,
    pub(super) entry_expression_ids: Vec<ExpressionId>,
    pub(super) parameters: Vec<(ParameterId, RuntimeId)>,
    pub(super) max_scalar_registers: usize,
    pub(super) max_field_registers: usize,
}

pub(super) struct RuntimeBuilder<'a> {
    engine: &'a Engine,
    entries: Vec<RuntimeEntry>,
    entry_expression_ids: Vec<ExpressionId>,
    parameters: Vec<(ParameterId, RuntimeId)>,
    /// Entries by what they compute: an expression or parameter, for the
    /// copy indices it uses (all 0 for one that uses none, shared by every
    /// copy).
    parameter_ids: HashMap<(ParameterId, CopyIndex), RuntimeId>,
    expression_ids: HashMap<(ExpressionId, CopyIndex), RuntimeId>,
    /// The copy outputs are built for now.
    copy: CopyIndex,
    max_scalar_registers: usize,
    max_field_registers: usize,
}

impl<'a> RuntimeBuilder<'a> {
    pub(super) fn new(engine: &'a Engine) -> Self {
        Self {
            engine,
            entries: Vec::new(),
            entry_expression_ids: Vec::new(),
            parameters: Vec::new(),
            parameter_ids: HashMap::new(),
            expression_ids: HashMap::new(),
            copy: CopyIndex::ZERO,
            max_scalar_registers: 0,
            max_field_registers: 0,
        }
    }

    /// The copy indices outputs built from now on are for. Index
    /// variables become constants of each copy, folded before compiling.
    pub(super) fn set_copy(&mut self, copy: CopyIndex) {
        self.copy = copy;
    }

    /// The current copy, restricted to the indices expression `id` uses.
    fn copy_of(&self, id: ExpressionId) -> CopyIndex {
        let used = self
            .engine
            .dependencies(id)
            .map(|dependencies| dependencies.variables)
            .unwrap_or_default();
        self.copy.restricted(used)
    }

    pub(super) fn build_output(
        &mut self,
        expression_id: ExpressionId,
    ) -> Result<RuntimeId, RuntimeBuildErrorKind> {
        let key = (expression_id, self.copy_of(expression_id));
        if let Some(&runtime_id) = self.expression_ids.get(&key) {
            return Ok(runtime_id);
        }

        self.engine.dependencies(expression_id)?;

        let expression = self
            .engine
            .expression(expression_id)
            .ok_or(EngineError::InvalidExpressionId)?;

        if let Some(parameter_id) = expression.parameter_id() {
            return self.build_parameter(parameter_id);
        }

        let parsed = expression
            .parsed()
            .map_err(|_| EngineError::Dependency(DependencyError::InvalidExpression))?;
        self.build_referenced_parameters(parsed.references())?;
        let runtime_id = self.build_entry(expression_id)?;
        self.expression_ids.insert(key, runtime_id);
        Ok(runtime_id)
    }

    pub(super) fn finish(self) -> RuntimeBuild {
        debug_assert_eq!(self.entries.len(), self.entry_expression_ids.len());
        RuntimeBuild {
            entries: self.entries,
            entry_expression_ids: self.entry_expression_ids,
            parameters: self.parameters,
            max_scalar_registers: self.max_scalar_registers,
            max_field_registers: self.max_field_registers,
        }
    }

    fn build_parameter(
        &mut self,
        parameter_id: ParameterId,
    ) -> Result<RuntimeId, RuntimeBuildErrorKind> {
        let expression_id = self
            .engine
            .parameter(parameter_id)
            .ok_or(EngineError::InvalidParameterId)?
            .expression_id();
        let copy = self.copy_of(expression_id);
        if let Some(&runtime_id) = self.parameter_ids.get(&(parameter_id, copy)) {
            return Ok(runtime_id);
        }

        let expression = self
            .engine
            .expression(expression_id)
            .ok_or(EngineError::InvalidExpressionId)?;

        let parsed = expression
            .parsed()
            .map_err(|_| EngineError::Dependency(DependencyError::InvalidExpression))?;
        self.build_referenced_parameters(parsed.references())?;
        let runtime_id = self.build_entry(expression_id)?;

        self.parameter_ids.insert((parameter_id, copy), runtime_id);
        self.expression_ids
            .insert((expression_id, copy), runtime_id);
        if copy.is_zero() {
            self.parameters.push((parameter_id, runtime_id));
        }
        Ok(runtime_id)
    }

    fn build_referenced_parameters(
        &mut self,
        references: &[ParameterReference],
    ) -> Result<(), RuntimeBuildErrorKind> {
        for parameter_id in references
            .iter()
            .map(|reference| reference.target.expect("dependencies validated references"))
        {
            self.build_parameter(parameter_id)?;
        }
        Ok(())
    }

    fn build_entry(
        &mut self,
        expression_id: ExpressionId,
    ) -> Result<RuntimeId, RuntimeBuildErrorKind> {
        let expression = self
            .engine
            .expression(expression_id)
            .ok_or(EngineError::InvalidExpressionId)?;
        let parsed = expression
            .parsed()
            .map_err(|_| EngineError::Dependency(DependencyError::InvalidExpression))?;
        // The entries of the parameters it uses, for this copy; built already.
        let parameter_ids: HashMap<ParameterId, RuntimeId> = parsed
            .references()
            .iter()
            .filter_map(|reference| reference.target)
            .filter_map(|id| {
                let expression_id = self.engine.parameter(id)?.expression_id();
                let key = (id, self.copy_of(expression_id));
                Some((id, *self.parameter_ids.get(&key)?))
            })
            .collect();
        let ast = replace_constant_parameters(
            self.engine,
            parsed.ast_root(),
            parsed.references(),
            &parameter_ids,
            &self.entries,
            self.copy,
        )?;
        let ast = simplify(ast).map_err(EngineError::from)?;
        let runtime_id = RuntimeId(self.entries.len());

        let entry = if let AstNode::Atom(Atom::Const(value)) = ast {
            RuntimeEntry::Constant(value)
        } else {
            let dependency_class =
                runtime_dependency_class(&ast, parsed.references(), &parameter_ids, &self.entries)?;
            let mut compiler = Compiler::new(parsed.references(), &parameter_ids);
            let result = compiler.compile(&ast)?;
            let register_count = compiler.instructions.len();
            match dependency_class {
                DependencyClass::Constant => {}
                DependencyClass::Time => {
                    self.max_scalar_registers = self.max_scalar_registers.max(register_count);
                }
                DependencyClass::Space | DependencyClass::SpaceTime => {
                    self.max_field_registers = self.max_field_registers.max(register_count);
                }
            }

            RuntimeEntry::Program(Program::new(
                dependency_class,
                compiler.instructions,
                compiler.lookups,
                result,
            ))
        };

        self.entries.push(entry);
        self.entry_expression_ids.push(expression_id);
        Ok(runtime_id)
    }
}

fn replace_constant_parameters(
    engine: &Engine,
    node: &AstNode,
    references: &[ParameterReference],
    parameter_ids: &HashMap<ParameterId, RuntimeId>,
    entries: &[RuntimeEntry],
    copy: CopyIndex,
) -> Result<AstNode, EngineError> {
    let replace =
        |node| replace_constant_parameters(engine, node, references, parameter_ids, entries, copy);
    match node {
        AstNode::Atom(Atom::Var(kind)) if let Some(index) = copy.get(*kind) => {
            Ok(AstNode::Atom(Atom::Const(index as Real)))
        }
        AstNode::Atom(Atom::Param { span, .. }) => {
            let parameter_id = parameter_for_span(references, *span)?;
            let runtime_id = parameter_ids
                .get(&parameter_id)
                .ok_or(EngineError::InvalidParameterId)?;

            match entries.get(runtime_id.0) {
                Some(RuntimeEntry::Constant(value)) => Ok(AstNode::Atom(Atom::Const(*value))),
                Some(RuntimeEntry::Program(_)) => Ok(node.clone()),
                None => Err(EngineError::InvalidParameterId),
            }
        }
        AstNode::Atom(_) => Ok(node.clone()),
        AstNode::UnaryOp { kind, node } => Ok(AstNode::UnaryOp {
            kind: *kind,
            node: Box::new(replace(node)?),
        }),
        AstNode::BinOp { kind, left, right } => Ok(AstNode::BinOp {
            kind: *kind,
            left: Box::new(replace(left)?),
            right: Box::new(replace(right)?),
        }),
        AstNode::Function { kind, arguments } => Ok(AstNode::Function {
            kind: *kind,
            arguments: arguments.iter().map(replace).collect::<Result<_, _>>()?,
        }),
        // The columns' numbers, which a table's constant cells give.
        AstNode::Lookup(lookup) => {
            let with_data = |column: &Column| -> Result<Column, EngineError> {
                let data = engine.column_data(column)?;
                Ok(Column {
                    data: Some(data),
                    ..column.clone()
                })
            };
            Ok(AstNode::Lookup(Box::new(Lookup {
                kind: lookup.kind,
                argument: replace(&lookup.argument)?,
                key: with_data(&lookup.key)?,
                value: with_data(&lookup.value)?,
            })))
        }
    }
}

fn runtime_dependency_class(
    node: &AstNode,
    references: &[ParameterReference],
    parameter_ids: &HashMap<ParameterId, RuntimeId>,
    entries: &[RuntimeEntry],
) -> Result<DependencyClass, EngineError> {
    let mut time = false;
    let mut space = false;
    collect_runtime_dependencies(
        node,
        references,
        parameter_ids,
        entries,
        &mut time,
        &mut space,
    )?;

    Ok(match (time, space) {
        (false, false) => DependencyClass::Constant,
        (true, false) => DependencyClass::Time,
        (false, true) => DependencyClass::Space,
        (true, true) => DependencyClass::SpaceTime,
    })
}

fn collect_runtime_dependencies(
    node: &AstNode,
    references: &[ParameterReference],
    parameter_ids: &HashMap<ParameterId, RuntimeId>,
    entries: &[RuntimeEntry],
    time: &mut bool,
    space: &mut bool,
) -> Result<(), EngineError> {
    match node {
        AstNode::Atom(Atom::Var(VarKind::T)) => *time = true,
        AstNode::Atom(Atom::Var(_)) => *space = true,
        AstNode::Atom(Atom::Param { span, .. }) => {
            let parameter_id = parameter_for_span(references, *span)?;
            let runtime_id = parameter_ids
                .get(&parameter_id)
                .ok_or(EngineError::InvalidParameterId)?;
            let class = entries
                .get(runtime_id.0)
                .ok_or(EngineError::InvalidParameterId)?
                .dependency_class();

            *time |= matches!(class, DependencyClass::Time | DependencyClass::SpaceTime);
            *space |= matches!(class, DependencyClass::Space | DependencyClass::SpaceTime);
        }
        AstNode::Atom(_) => {}
        AstNode::UnaryOp { node, .. } => {
            collect_runtime_dependencies(node, references, parameter_ids, entries, time, space)?;
        }
        AstNode::BinOp { left, right, .. } => {
            collect_runtime_dependencies(left, references, parameter_ids, entries, time, space)?;
            collect_runtime_dependencies(right, references, parameter_ids, entries, time, space)?;
        }
        AstNode::Function { arguments, .. } => {
            for argument in arguments {
                collect_runtime_dependencies(
                    argument,
                    references,
                    parameter_ids,
                    entries,
                    time,
                    space,
                )?;
            }
        }
        AstNode::Lookup(lookup) => collect_runtime_dependencies(
            &lookup.argument,
            references,
            parameter_ids,
            entries,
            time,
            space,
        )?,
    }

    Ok(())
}

struct Compiler<'a> {
    references: &'a [ParameterReference],
    parameter_ids: &'a HashMap<ParameterId, RuntimeId>,
    instructions: Vec<Instruction>,
    lookups: Vec<LookupTable>,
}

impl<'a> Compiler<'a> {
    fn new(
        references: &'a [ParameterReference],
        parameter_ids: &'a HashMap<ParameterId, RuntimeId>,
    ) -> Self {
        Self {
            references,
            parameter_ids,
            instructions: Vec::new(),
            lookups: Vec::new(),
        }
    }

    fn compile(&mut self, node: &AstNode) -> Result<Register, RuntimeBuildErrorKind> {
        match node {
            AstNode::Atom(Atom::Const(value)) => self.emit(Instruction::Constant(*value)),
            AstNode::Atom(Atom::BuiltinConst(constant)) => {
                self.emit(Instruction::Constant(constant.value()))
            }
            AstNode::Atom(Atom::Var(kind)) => self.emit(match kind {
                VarKind::T => Instruction::LoadTime,
                VarKind::X => Instruction::LoadX,
                VarKind::Y => Instruction::LoadY,
                VarKind::Z => Instruction::LoadZ,
                VarKind::I | VarKind::J | VarKind::K | VarKind::N | VarKind::M | VarKind::U => {
                    unreachable!("copy indices and $u are replaced by constants before compiling")
                }
            }),
            AstNode::Atom(Atom::Param { span, .. }) => {
                let parameter_id = parameter_for_span(self.references, *span)?;
                let runtime_id = *self
                    .parameter_ids
                    .get(&parameter_id)
                    .ok_or(EngineError::InvalidParameterId)?;
                self.emit(Instruction::LoadEntry(runtime_id))
            }
            AstNode::UnaryOp { kind, node } => {
                let input = self.compile(node)?;
                self.emit(match kind {
                    UnaryOpKind::Neg => Instruction::Neg(input),
                    UnaryOpKind::Inv => Instruction::Inv(input),
                })
            }
            AstNode::BinOp { kind, left, right }
                if *kind == BinOpKind::Pow && constant_value(right) == Some(2.0) =>
            {
                let input = self.compile(left)?;
                self.emit(Instruction::Square(input))
            }
            AstNode::BinOp { kind, left, right } => {
                let left = self.compile(left)?;
                let right = self.compile(right)?;
                self.emit(match kind {
                    BinOpKind::Add => Instruction::Add(left, right),
                    BinOpKind::Sub => Instruction::Sub(left, right),
                    BinOpKind::Mul => Instruction::Mul(left, right),
                    BinOpKind::Div => Instruction::Div(left, right),
                    BinOpKind::Pow => Instruction::Pow(left, right),
                })
            }
            AstNode::Function { kind, arguments }
                if *kind == MathFunction::Pow && constant_value(&arguments[1]) == Some(2.0) =>
            {
                let input = self.compile(&arguments[0])?;
                self.emit(Instruction::Square(input))
            }
            AstNode::Function {
                kind: MathFunction::Line(line),
                arguments,
            } => {
                let mut registers = [Register(0); 5];
                for (slot, argument) in registers.iter_mut().zip(arguments) {
                    *slot = self.compile(argument)?;
                }
                self.emit(Instruction::Line(*line, registers, arguments.len() as u8))
            }
            AstNode::Function { kind, arguments } => {
                let first = self.compile(&arguments[0])?;
                let second = if arguments.len() == 2 {
                    Some(self.compile(&arguments[1])?)
                } else {
                    None
                };
                self.emit(function_instruction(*kind, first, second))
            }
            AstNode::Lookup(lookup) => {
                let input = self.compile(&lookup.argument)?;
                let (Some(keys), Some(values)) = (&lookup.key.data, &lookup.value.data) else {
                    unreachable!("columns are filled before compiling")
                };
                check_key_column(keys).map_err(EngineError::from)?;
                let index = u16::try_from(self.lookups.len())
                    .map_err(|_| RuntimeBuildErrorKind::ProgramTooLarge)?;
                self.lookups.push(LookupTable {
                    kind: lookup.kind,
                    keys: keys.clone(),
                    values: values.clone(),
                });
                self.emit(Instruction::Lookup(index, input))
            }
        }
    }

    fn emit(&mut self, instruction: Instruction) -> Result<Register, RuntimeBuildErrorKind> {
        let register = u16::try_from(self.instructions.len())
            .map(Register)
            .map_err(|_| RuntimeBuildErrorKind::ProgramTooLarge)?;
        self.instructions.push(instruction);
        Ok(register)
    }
}

fn function_instruction(
    function: MathFunction,
    first: Register,
    second: Option<Register>,
) -> Instruction {
    let second = || second.expect("binary function has two parsed arguments");

    match function {
        MathFunction::Abs => Instruction::Abs(first),
        MathFunction::Sqrt => Instruction::Sqrt(first),
        MathFunction::Cbrt => Instruction::Cbrt(first),
        MathFunction::Exp => Instruction::Exp(first),
        MathFunction::Exp2 => Instruction::Exp2(first),
        MathFunction::Ln => Instruction::Ln(first),
        MathFunction::Log2 => Instruction::Log2(first),
        MathFunction::Log10 => Instruction::Log10(first),
        MathFunction::Sin => Instruction::Sin(first),
        MathFunction::Cos => Instruction::Cos(first),
        MathFunction::Tan => Instruction::Tan(first),
        MathFunction::Asin => Instruction::Asin(first),
        MathFunction::Acos => Instruction::Acos(first),
        MathFunction::Atan => Instruction::Atan(first),
        MathFunction::Sinh => Instruction::Sinh(first),
        MathFunction::Cosh => Instruction::Cosh(first),
        MathFunction::Tanh => Instruction::Tanh(first),
        MathFunction::Asinh => Instruction::Asinh(first),
        MathFunction::Acosh => Instruction::Acosh(first),
        MathFunction::Atanh => Instruction::Atanh(first),
        MathFunction::Floor => Instruction::Floor(first),
        MathFunction::Ceil => Instruction::Ceil(first),
        MathFunction::Round => Instruction::Round(first),
        MathFunction::Trunc => Instruction::Trunc(first),
        MathFunction::Fract => Instruction::Fract(first),
        MathFunction::Signum => Instruction::Signum(first),
        MathFunction::Atan2 => Instruction::Atan2(first, second()),
        MathFunction::Hypot => Instruction::Hypot(first, second()),
        MathFunction::Min => Instruction::Min(first, second()),
        MathFunction::Max => Instruction::Max(first, second()),
        MathFunction::Pow => Instruction::Pow(first, second()),
        MathFunction::Log => Instruction::Log(first, second()),
        MathFunction::Line(_) => unreachable!("line functions are compiled apart"),
    }
}

fn parameter_for_span(
    references: &[ParameterReference],
    span: crate::expressions::Span,
) -> Result<ParameterId, EngineError> {
    references
        .iter()
        .find(|reference| reference.span == span)
        .and_then(|reference| reference.target)
        .ok_or(EngineError::InvalidParameterId)
}

fn constant_value(node: &AstNode) -> Option<Real> {
    match node {
        AstNode::Atom(Atom::Const(value)) => Some(*value),
        _ => None,
    }
}
