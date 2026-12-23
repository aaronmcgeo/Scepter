//! A small layer over rspirv: typed values, buffers, `if` and loops.
//!
//! rspirv reports a misuse (an instruction outside of a block) as an error of every single call. They are
//! collected here: [`Shader::finish`] returns None if anything went wrong.

use rspirv::binary::Assemble;
use rspirv::dr::{Builder, InsertPoint, Instruction, Operand};
use rspirv::spirv::{
    AddressingModel, BuiltIn, Capability, Decoration, ExecutionMode, ExecutionModel,
    FunctionControl, LoopControl, MemoryModel, MemorySemantics, Op, Scope, SelectionControl,
    StorageClass, Word,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    F32,
    I32,
    I64,
    U32,
    Bool,
    /// Four f32.
    Vec4,
}

/// A value: its SPIR-V id and its type.
#[derive(Clone, Copy, Debug)]
pub struct V {
    pub id: Word,
    pub ty: Ty,
}

pub struct Loop {
    variable: Word,
    /// The number of the current round.
    pub index: V,
    head: Word,
    next: Word,
    after: Word,
}

pub struct Shader {
    b: Builder,
    glsl: Word,
    invocation: Word,
    /// The buffers, for the interface of the entry point.
    interface: Vec<Word>,
    main: Word,
    failed: bool,
}

impl Shader {
    pub fn new(int64: bool) -> Shader {
        let mut b = Builder::new();
        b.set_version(1, 5);
        b.capability(Capability::Shader);
        b.capability(Capability::SignedZeroInfNanPreserve);
        if int64 {
            b.capability(Capability::Int64);
        }
        let glsl = b.ext_inst_import("GLSL.std.450");
        b.memory_model(AddressingModel::Logical, MemoryModel::GLSL450);
        let word = b.type_int(32, 0);
        let vector = b.type_vector(word, 3);
        let pointer = b.type_pointer(None, StorageClass::Input, vector);
        let invocation = b.variable(pointer, None, StorageClass::Input, None);
        b.decorate(
            invocation,
            Decoration::BuiltIn,
            [Operand::BuiltIn(BuiltIn::GlobalInvocationId)],
        );
        Shader {
            b,
            glsl,
            invocation,
            interface: vec![invocation],
            main: 0,
            failed: false,
        }
    }

    fn ty(&mut self, t: Ty) -> Word {
        match t {
            Ty::F32 => self.b.type_float(32, None),
            Ty::I32 => self.b.type_int(32, 1),
            Ty::I64 => self.b.type_int(64, 1),
            Ty::U32 => self.b.type_int(32, 0),
            Ty::Bool => self.b.type_bool(),
            Ty::Vec4 => {
                let item = self.b.type_float(32, None);
                self.b.type_vector(item, 4)
            }
        }
    }

    fn check<T: Default>(&mut self, r: Result<T, rspirv::dr::Error>) -> T {
        self.failed |= r.is_err();
        r.unwrap_or_default()
    }

    /// Any instruction with a result.
    fn emit(&mut self, op: Op, t: Ty, operands: Vec<Operand>) -> V {
        let (ty, id) = (self.ty(t), self.b.id());
        let i = Instruction::new(op, Some(ty), Some(id), operands);
        let r = self.b.insert_into_block(InsertPoint::End, i);
        self.check(r);
        V { id, ty: t }
    }

    pub fn un(&mut self, op: Op, t: Ty, x: V) -> V {
        self.emit(op, t, vec![Operand::IdRef(x.id)])
    }

    pub fn bin(&mut self, op: Op, t: Ty, x: V, y: V) -> V {
        self.emit(op, t, vec![Operand::IdRef(x.id), Operand::IdRef(y.id)])
    }

    /// A function of GLSL.std.450.
    pub fn glsl(&mut self, function: u32, x: V) -> V {
        let set = Operand::IdRef(self.glsl);
        let which = Operand::LiteralExtInstInteger(function);
        self.emit(Op::ExtInst, x.ty, vec![set, which, Operand::IdRef(x.id)])
    }

    pub fn select(&mut self, condition: V, x: V, y: V) -> V {
        let operands = [condition, x, y].map(|v| Operand::IdRef(v.id));
        self.emit(Op::Select, x.ty, operands.to_vec())
    }

    fn arithmetic(&mut self, float: Op, whole: Op, x: V, y: V) -> V {
        let op = if x.ty == Ty::F32 { float } else { whole };
        self.bin(op, x.ty, x, y)
    }

    pub fn add(&mut self, x: V, y: V) -> V {
        self.arithmetic(Op::FAdd, Op::IAdd, x, y)
    }

    pub fn sub(&mut self, x: V, y: V) -> V {
        self.arithmetic(Op::FSub, Op::ISub, x, y)
    }

    pub fn mul(&mut self, x: V, y: V) -> V {
        self.arithmetic(Op::FMul, Op::IMul, x, y)
    }

    pub fn div(&mut self, x: V, y: V) -> V {
        self.bin(Op::FDiv, Ty::F32, x, y)
    }

    // ---- four numbers at once ----

    pub fn vec4(&mut self, items: [V; 4]) -> V {
        let operands = items.map(|v| Operand::IdRef(v.id));
        self.emit(Op::CompositeConstruct, Ty::Vec4, operands.to_vec())
    }

    pub fn part(&mut self, v: V, i: u32) -> V {
        let operands = vec![Operand::IdRef(v.id), Operand::LiteralBit32(i)];
        self.emit(Op::CompositeExtract, Ty::F32, operands)
    }

    /// `sum + v * by`.
    pub fn add_scaled(&mut self, sum: V, v: V, by: V) -> V {
        let product = self.bin(Op::VectorTimesScalar, Ty::Vec4, v, by);
        self.bin(Op::FAdd, Ty::Vec4, sum, product)
    }

    /// Compute this exactly as written: the driver may not combine it with what is around it.
    pub fn exact(&mut self, x: V) -> V {
        self.b.decorate(x.id, Decoration::NoContraction, []);
        x
    }

    /// `lt`, `le` ... as in C: a comparison with NaN is false, except `ne`.
    pub fn compare(&mut self, f: &str, x: V, y: V) -> Option<V> {
        let float = x.ty == Ty::F32;
        let op = match (f, float) {
            ("lt", true) => Op::FOrdLessThan,
            ("le", true) => Op::FOrdLessThanEqual,
            ("gt", true) => Op::FOrdGreaterThan,
            ("ge", true) => Op::FOrdGreaterThanEqual,
            ("eq", true) => Op::FOrdEqual,
            ("ne", true) => Op::FUnordNotEqual,
            ("lt", false) => Op::SLessThan,
            ("le", false) => Op::SLessThanEqual,
            ("gt", false) => Op::SGreaterThan,
            ("ge", false) => Op::SGreaterThanEqual,
            ("eq", false) => Op::IEqual,
            ("ne", false) => Op::INotEqual,
            _ => return None,
        };
        Some(self.bin(op, Ty::Bool, x, y))
    }

    pub fn convert(&mut self, x: V, to: Ty) -> V {
        match (x.ty, to) {
            (a, b) if a == b => x,
            (Ty::F32, _) => self.un(Op::ConvertFToS, to, x),
            (_, Ty::F32) => self.un(Op::ConvertSToF, to, x),
            _ => self.un(Op::SConvert, to, x),
        }
    }

    /// An i64 from its two halves.
    pub fn join(&mut self, low: V, high: V) -> V {
        // Widen through i32: the upper half brings the sign, the lower one must not.
        let (low, high) = (
            self.un(Op::Bitcast, Ty::I32, low),
            self.un(Op::Bitcast, Ty::I32, high),
        );
        let (low, high) = (self.convert(low, Ty::I64), self.convert(high, Ty::I64));
        let (shift, mask) = (self.i64(32), self.i64(0xffff_ffff));
        let high = self.bin(Op::ShiftLeftLogical, Ty::I64, high, shift);
        let low = self.bin(Op::BitwiseAnd, Ty::I64, low, mask);
        self.bin(Op::BitwiseOr, Ty::I64, high, low)
    }

    // ---- constants ----

    fn word(&mut self, t: Ty, bits: u32) -> V {
        let ty = self.ty(t);
        let id = self.b.constant_bit32(ty, bits);
        V { id, ty: t }
    }

    pub fn u32(&mut self, x: u32) -> V {
        self.word(Ty::U32, x)
    }

    pub fn i32(&mut self, x: i32) -> V {
        self.word(Ty::I32, x as u32)
    }

    pub fn f32(&mut self, x: f32) -> V {
        self.word(Ty::F32, x.to_bits())
    }

    pub fn i64(&mut self, x: i64) -> V {
        let ty = self.ty(Ty::I64);
        let id = self.b.constant_bit64(ty, x as u64);
        V { id, ty: Ty::I64 }
    }

    pub fn constant(&mut self, t: Ty, x: f64) -> V {
        match t {
            Ty::F32 => self.f32(x as f32),
            Ty::I64 => self.i64(x as i64),
            Ty::I32 => self.i32(x as i32),
            _ => self.u32(x as u32),
        }
    }

    /// What a sum, a maximum and a minimum start with.
    pub fn starts(&mut self, t: Ty) -> (V, V, V) {
        match t {
            Ty::F32 => (
                self.f32(0.0),
                self.f32(f32::NEG_INFINITY),
                self.f32(f32::INFINITY),
            ),
            Ty::I64 => (self.i64(0), self.i64(i64::MIN), self.i64(i64::MAX)),
            _ => (self.i32(0), self.i32(i32::MIN), self.i32(i32::MAX)),
        }
    }

    /// A constant that the runtime sets when it makes the pipeline.
    pub fn spec_constant(&mut self, number: u32, default: u32) -> V {
        let ty = self.ty(Ty::U32);
        let id = self.b.spec_constant_bit32(ty, default);
        self.b
            .decorate(id, Decoration::SpecId, [Operand::LiteralBit32(number)]);
        V { id, ty: Ty::U32 }
    }

    // ---- buffers ----

    /// A storage buffer: an array of `t` without a length.
    pub fn buffer(&mut self, binding: u32, t: Ty, read_only: bool) -> Word {
        let item = self.ty(t);
        // Types with their own decorations must not be shared, so they are not looked up.
        let id = self.b.id();
        let array = self.b.type_runtime_array_id(Some(id), item);
        let size = if t == Ty::I64 { 8 } else { 4 };
        self.b.decorate(
            array,
            Decoration::ArrayStride,
            [Operand::LiteralBit32(size)],
        );
        let id = self.b.id();
        let block = self.b.type_struct_id(Some(id), [array]);
        self.b.decorate(block, Decoration::Block, []);
        self.b
            .member_decorate(block, 0, Decoration::Offset, [Operand::LiteralBit32(0)]);
        if read_only {
            self.b
                .member_decorate(block, 0, Decoration::NonWritable, []);
        }
        let pointer = self
            .b
            .type_pointer(None, StorageClass::StorageBuffer, block);
        let v = self
            .b
            .variable(pointer, None, StorageClass::StorageBuffer, None);
        self.b
            .decorate(v, Decoration::DescriptorSet, [Operand::LiteralBit32(0)]);
        self.b
            .decorate(v, Decoration::Binding, [Operand::LiteralBit32(binding)]);
        self.interface.push(v);
        v
    }

    fn item(&mut self, buffer: Word, t: Ty, at: V) -> Word {
        let ty = self.ty(t);
        let pointer = self.b.type_pointer(None, StorageClass::StorageBuffer, ty);
        let zero = self.u32(0).id;
        let r = self.b.access_chain(pointer, None, buffer, [zero, at.id]);
        self.check(r)
    }

    pub fn read(&mut self, buffer: Word, t: Ty, at: V) -> V {
        let p = self.item(buffer, t, at);
        self.load(p, t)
    }

    pub fn write(&mut self, buffer: Word, at: V, x: V) {
        let p = self.item(buffer, x.ty, at);
        self.store(p, x);
    }

    /// Word `at` of the parameters.
    pub fn param(&mut self, params: Word, at: u32) -> V {
        let at = self.u32(at);
        self.read(params, Ty::U32, at)
    }

    pub fn load(&mut self, pointer: Word, t: Ty) -> V {
        self.emit(Op::Load, t, vec![Operand::IdRef(pointer)])
    }

    pub fn store(&mut self, pointer: Word, x: V) {
        let r = self.b.store(pointer, x.id, None, []);
        self.check(r);
    }

    // ---- memory that a workgroup shares ----

    /// `n` items that every invocation of the workgroup sees.
    pub fn shared(&mut self, t: Ty, n: u32) -> Word {
        let (item, n) = (self.ty(t), self.u32(n).id);
        let array = self.b.type_array(item, n);
        let pointer = self.b.type_pointer(None, StorageClass::Workgroup, array);
        let v = self
            .b
            .variable(pointer, None, StorageClass::Workgroup, None);
        self.interface.push(v);
        v
    }

    pub fn shared_item(&mut self, array: Word, t: Ty, at: V) -> Word {
        let ty = self.ty(t);
        let pointer = self.b.type_pointer(None, StorageClass::Workgroup, ty);
        let r = self.b.access_chain(pointer, None, array, [at.id]);
        self.check(r)
    }

    /// Wait for the whole workgroup; what it wrote to the shared memory is visible afterwards.
    pub fn barrier(&mut self) {
        let scope = self.u32(Scope::Workgroup as u32).id;
        let what = MemorySemantics::ACQUIRE_RELEASE | MemorySemantics::WORKGROUP_MEMORY;
        let what = self.u32(what.bits()).id;
        let r = self.b.control_barrier(scope, scope, what);
        self.check(r);
    }

    // ---- functions ----

    /// A function with one parameter. Its variables come next ([`Shader::local`]), then its body.
    pub fn begin_function(&mut self, result: Ty, parameter: Ty) -> (Word, V) {
        let (r, p) = (self.ty(result), self.ty(parameter));
        let t = self.b.type_function(r, [p]);
        let f = self.b.begin_function(r, None, FunctionControl::INLINE, t);
        let f = self.check(f);
        let id = self.b.function_parameter(p);
        let id = self.check(id);
        let block = self.b.begin_block(None);
        self.check(block);
        (f, V { id, ty: parameter })
    }

    pub fn begin_main(&mut self, local: u32) {
        let void = self.b.type_void();
        let t = self.b.type_function(void, []);
        let f = self.b.begin_function(void, None, FunctionControl::NONE, t);
        self.main = self.check(f);
        self.b
            .execution_mode(self.main, ExecutionMode::LocalSize, [local, 1, 1]);
        // NaN and infinity mean the same as on the CPU.
        self.b
            .execution_mode(self.main, ExecutionMode::SignedZeroInfNanPreserve, [32]);
        let block = self.b.begin_block(None);
        self.check(block);
    }

    /// A variable of the function. All of them have to come before the rest of it.
    pub fn local(&mut self, t: Ty) -> Word {
        let ty = self.ty(t);
        let pointer = self.b.type_pointer(None, StorageClass::Function, ty);
        self.b.variable(pointer, None, StorageClass::Function, None)
    }

    /// Only for the reader: the variables end here.
    pub fn begin_body(&mut self) {}

    pub fn end_function(&mut self, v: V) {
        let r = self.b.ret_value(v.id);
        self.check(r);
        let r = self.b.end_function();
        self.check(r);
    }

    pub fn call(&mut self, f: Word, result: Ty, x: V) -> V {
        let operands = vec![Operand::IdRef(f), Operand::IdRef(x.id)];
        self.emit(Op::FunctionCall, result, operands)
    }

    /// The number of this invocation.
    pub fn invocation(&mut self) -> V {
        let ty = self.ty(Ty::U32);
        let pointer = self.b.type_pointer(None, StorageClass::Input, ty);
        let zero = self.u32(0).id;
        let r = self.b.access_chain(pointer, None, self.invocation, [zero]);
        let p = self.check(r);
        self.load(p, Ty::U32)
    }

    /// The finished module as words.
    pub fn finish(mut self) -> Option<Vec<u32>> {
        let r = self.b.ret();
        self.check(r);
        let r = self.b.end_function();
        self.check(r);
        let interface = std::mem::take(&mut self.interface);
        self.b
            .entry_point(ExecutionModel::GLCompute, self.main, "main", interface);
        (!self.failed).then(|| self.b.module().assemble())
    }

    // ---- control flow ----

    /// Returns the block after the `if`, for [`Shader::end_if`].
    pub fn begin_if(&mut self, condition: V) -> Word {
        let (inside, after) = (self.b.id(), self.b.id());
        let r = self.b.selection_merge(after, SelectionControl::NONE);
        self.check(r);
        let r = self.b.branch_conditional(condition.id, inside, after, []);
        self.check(r);
        self.block(inside);
        after
    }

    pub fn end_if(&mut self, after: Word) {
        self.jump(after);
        self.block(after);
    }

    fn jump(&mut self, to: Word) {
        let r = self.b.branch(to);
        self.check(r);
    }

    fn block(&mut self, label: Word) {
        let r = self.b.begin_block(Some(label));
        self.check(r);
    }

    /// `for variable in from..to`.
    pub fn begin_loop(&mut self, variable: Word, from: V, to: V) -> Loop {
        let [head, test, body, next, after] = [(); 5].map(|()| self.b.id());
        self.store(variable, from);
        self.jump(head);
        self.block(head);
        let r = self.b.loop_merge(after, next, LoopControl::NONE, []);
        self.check(r);
        self.jump(test);
        self.block(test);
        let index = self.load(variable, Ty::U32);
        let more = self.bin(Op::ULessThan, Ty::Bool, index, to);
        let r = self.b.branch_conditional(more.id, body, after, []);
        self.check(r);
        self.block(body);
        Loop {
            variable,
            index,
            head,
            next,
            after,
        }
    }

    pub fn end_loop(&mut self, l: Loop, one: V) {
        self.jump(l.next);
        self.block(l.next);
        let more = self.bin(Op::IAdd, Ty::U32, l.index, one);
        self.store(l.variable, more);
        self.jump(l.head);
        self.block(l.after);
    }
}
