use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::marker::PhantomData;
use std::rc::{Rc, Weak};

const MAX_FLUSH_ITERATIONS: usize = 10_000;

/// Generational index for safe slot reclamation without stale-ID aliasing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SlotKey {
    index: usize,
    generation: u64,
}

struct Slot<T> {
    generation: u64,
    value: Option<T>,
}

struct SlotMap<T> {
    slots: Vec<Slot<T>>,
    free: Vec<usize>,
    alive: usize,
}

impl<T> SlotMap<T> {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            alive: 0,
        }
    }

    fn insert(&mut self, value: T) -> SlotKey {
        self.alive += 1;
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index];
            slot.generation = slot.generation.wrapping_add(1);
            slot.value = Some(value);
            SlotKey {
                index,
                generation: slot.generation,
            }
        } else {
            let index = self.slots.len();
            self.slots.push(Slot {
                generation: 0,
                value: Some(value),
            });
            SlotKey {
                index,
                generation: 0,
            }
        }
    }

    fn get(&self, key: SlotKey) -> Option<&T> {
        let slot = self.slots.get(key.index)?;
        if slot.generation == key.generation {
            slot.value.as_ref()
        } else {
            None
        }
    }

    fn get_mut(&mut self, key: SlotKey) -> Option<&mut T> {
        let slot = self.slots.get_mut(key.index)?;
        if slot.generation == key.generation {
            slot.value.as_mut()
        } else {
            None
        }
    }

    fn remove(&mut self, key: SlotKey) -> Option<T> {
        let slot = self.slots.get_mut(key.index)?;
        if slot.generation != key.generation {
            return None;
        }
        let val = slot.value.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(key.index);
        self.alive -= 1;
        Some(val)
    }

    fn contains(&self, key: SlotKey) -> bool {
        self.get(key).is_some()
    }

    fn len_alive(&self) -> usize {
        self.alive
    }
}

/// Identifier for a reactive ownership scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScopeId(SlotKey);

/// Identifier for a signal node inside the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SignalId(SlotKey);

/// Identifier for an effect node inside the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct EffectId(SlotKey);

/// A handle to the reactive runtime.
///
/// The runtime owns all signals, effects, and scopes in generational slot maps
/// so disposed scopes actually release their memory and reclaim indices.
#[derive(Clone)]
pub struct ReactiveRuntime {
    inner: Rc<RefCell<RuntimeInner>>,
    root_scope: ScopeId,
}

/// A reactive ownership scope grouping signals, effects, child scopes, and
/// cleanup callbacks so they can be disposed together deterministically.
#[derive(Clone)]
pub struct Scope {
    id: ScopeId,
    runtime: ReactiveRuntime,
}

/// A reactive signal holding a value of type `T`.
///
/// Internally this is a lightweight handle (a generational ID plus a weak pointer
/// to the runtime). Cloning a signal is cheap.
pub struct Signal<T> {
    id: SignalId,
    runtime: Weak<RefCell<RuntimeInner>>,
    root_scope: ScopeId,
    _marker: PhantomData<T>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            runtime: self.runtime.clone(),
            root_scope: self.root_scope,
            _marker: PhantomData,
        }
    }
}

impl<T> PartialEq for Signal<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Weak::ptr_eq(&self.runtime, &other.runtime)
    }
}

impl<T> Eq for Signal<T> {}

/// A derived value built on top of a `Signal<T>` plus an internal effect that
/// keeps it in sync with its dependencies.
pub struct Memo<T> {
    signal: Signal<T>,
    _effect: EffectHandle,
    _marker: PhantomData<T>,
}

impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        Self {
            signal: self.signal.clone(),
            _effect: self._effect.clone(),
            _marker: PhantomData,
        }
    }
}

/// A handle to a registered effect.
///
/// Effects live until either `EffectHandle::dispose` or their owning scope's
/// `dispose_scope` is called.
#[derive(Clone)]
pub struct EffectHandle {
    id: EffectId,
    runtime: Weak<RefCell<RuntimeInner>>,
}

impl EffectHandle {
    /// Deactivate and free this effect, detaching it from all subscribed signals.
    pub fn dispose(&self) {
        if let Some(inner_rc) = self.runtime.upgrade() {
            let mut inner = inner_rc.borrow_mut();
            inner.remove_effect(self.id);
        }
    }

    /// Returns true if this effect is still active in the runtime.
    pub fn is_alive(&self) -> bool {
        self.runtime
            .upgrade()
            .map(|r| r.borrow().effects.contains(self.id.0))
            .unwrap_or(false)
    }
}

struct RuntimeInner {
    signals: SlotMap<SignalNode>,
    effects: SlotMap<EffectNode>,
    scopes: SlotMap<ScopeNode>,

    /// Stack of currently executing effects. `None` entries represent `untrack()` frames.
    effect_stack: Vec<Option<EffectId>>,
    /// Stack of active ownership scopes (used by `Signal::map`, `current_scope`, etc.).
    scope_stack: Vec<ScopeId>,

    batch_depth: usize,
    flushing: bool,
    pending_effects: VecDeque<EffectId>,
    pending_set: HashSet<EffectId>,
}

struct SignalNode {
    value: Option<Box<dyn Any>>,
    subscribers: Vec<EffectId>,
    scope: ScopeId,
}

struct EffectNode {
    callback: Rc<dyn Fn()>,
    dependencies: Vec<SignalId>,
    scope: ScopeId,
}

struct ScopeNode {
    parent: Option<ScopeId>,
    children: Vec<ScopeId>,
    signals: Vec<SignalId>,
    effects: Vec<EffectId>,
    cleanups: Vec<Box<dyn FnOnce()>>,
}

struct EffectStackGuard {
    inner: Rc<RefCell<RuntimeInner>>,
}

impl Drop for EffectStackGuard {
    fn drop(&mut self) {
        self.inner.borrow_mut().effect_stack.pop();
    }
}

struct ScopeStackGuard {
    inner: Rc<RefCell<RuntimeInner>>,
}

impl Drop for ScopeStackGuard {
    fn drop(&mut self) {
        self.inner.borrow_mut().scope_stack.pop();
    }
}

struct FlushGuard {
    inner: Rc<RefCell<RuntimeInner>>,
}

impl Drop for FlushGuard {
    fn drop(&mut self) {
        self.inner.borrow_mut().flushing = false;
    }
}

impl ReactiveRuntime {
    /// Create a new reactive runtime with a root scope.
    pub fn new() -> Self {
        let mut scopes = SlotMap::new();
        let root_key = scopes.insert(ScopeNode {
            parent: None,
            children: Vec::new(),
            signals: Vec::new(),
            effects: Vec::new(),
            cleanups: Vec::new(),
        });
        let root_scope = ScopeId(root_key);

        let inner = RuntimeInner {
            signals: SlotMap::new(),
            effects: SlotMap::new(),
            scopes,
            effect_stack: Vec::new(),
            scope_stack: Vec::new(),
            batch_depth: 0,
            flushing: false,
            pending_effects: VecDeque::new(),
            pending_set: HashSet::new(),
        };

        Self {
            inner: Rc::new(RefCell::new(inner)),
            root_scope,
        }
    }

    fn from_inner(inner: Rc<RefCell<RuntimeInner>>, root_scope: ScopeId) -> Self {
        Self { inner, root_scope }
    }

    fn downgrade(&self) -> Weak<RefCell<RuntimeInner>> {
        Rc::downgrade(&self.inner)
    }

    /// Get the root scope.
    pub fn root_scope(&self) -> Scope {
        Scope {
            id: self.root_scope,
            runtime: self.clone(),
        }
    }

    /// Get the currently active owner scope, falling back to the root scope.
    pub fn current_scope(&self) -> Scope {
        let id = {
            let inner = self.inner.borrow();
            inner
                .scope_stack
                .iter()
                .rev()
                .copied()
                .find(|sid| inner.scopes.contains(sid.0))
                .unwrap_or(self.root_scope)
        };
        Scope {
            id,
            runtime: self.clone(),
        }
    }

    /// Run a closure with `scope` set as the active owner scope.
    ///
    /// Any `Signal::map`, `create_signal`, `create_memo`, or `create_effect`
    /// invoked on the runtime inside `f` will attach to `scope` and be
    /// automatically disposed when `scope` is disposed.
    pub fn with_scope<R>(&self, scope: ScopeId, f: impl FnOnce() -> R) -> R {
        self.inner.borrow_mut().scope_stack.push(scope);
        let _guard = ScopeStackGuard {
            inner: self.inner.clone(),
        };
        f()
    }

    /// Run a closure without tracking any signal reads into the enclosing effect.
    pub fn untrack<R>(&self, f: impl FnOnce() -> R) -> R {
        self.inner.borrow_mut().effect_stack.push(None);
        let _guard = EffectStackGuard {
            inner: self.inner.clone(),
        };
        f()
    }

    /// Create a child scope under the given parent.
    pub fn create_child_scope(&self, parent: ScopeId) -> Scope {
        let mut inner = self.inner.borrow_mut();
        let key = inner.scopes.insert(ScopeNode {
            parent: Some(parent),
            children: Vec::new(),
            signals: Vec::new(),
            effects: Vec::new(),
            cleanups: Vec::new(),
        });
        let id = ScopeId(key);
        if let Some(parent_node) = inner.scopes.get_mut(parent.0) {
            parent_node.children.push(id);
        }
        Scope {
            id,
            runtime: self.clone(),
        }
    }

    /// Recursively dispose a scope and all of its descendant scopes.
    ///
    /// - All descendant scopes are disposed bottom-up first.
    /// - Effects are unsubscribed from every signal and freed.
    /// - Signals owned by the scope are freed and their slots reclaimed.
    /// - Registered `on_cleanup` callbacks are invoked outside the runtime borrow.
    pub fn dispose_scope(&self, scope: ScopeId) {
        let cleanups = {
            let mut inner = self.inner.borrow_mut();
            inner.dispose_scope_recursive(scope)
        };
        for cleanup in cleanups {
            cleanup();
        }
    }

    /// Create a signal in the current scope (or root scope if none is active).
    pub fn create_signal<T: 'static>(&self, initial: T) -> Signal<T> {
        self.current_scope().create_signal(initial)
    }

    /// Create a memo in the current scope (or root scope if none is active).
    pub fn create_memo<T: 'static>(&self, f: impl Fn() -> T + 'static) -> Memo<T> {
        self.current_scope().create_memo(f)
    }

    /// Create a memo with equality short-circuiting in the current scope.
    pub fn create_memo_eq<T: PartialEq + 'static>(&self, f: impl Fn() -> T + 'static) -> Memo<T> {
        self.current_scope().create_memo_eq(f)
    }

    /// Create an effect in the current scope (or root scope if none is active).
    pub fn create_effect(&self, f: impl Fn() + 'static) -> EffectHandle {
        self.current_scope().create_effect(f)
    }

    /// Execute a closure in a batch: multiple `set`/`update` calls inside
    /// the closure only flush dependent effects once at the outermost batch end.
    pub fn batch<R>(&self, f: impl FnOnce() -> R) -> R {
        {
            let mut inner = self.inner.borrow_mut();
            inner.batch_depth += 1;
        }

        struct BatchDepthGuard {
            inner: Rc<RefCell<RuntimeInner>>,
        }
        impl Drop for BatchDepthGuard {
            fn drop(&mut self) {
                let mut inner = self.inner.borrow_mut();
                inner.batch_depth = inner.batch_depth.saturating_sub(1);
            }
        }

        let result = {
            let _guard = BatchDepthGuard {
                inner: self.inner.clone(),
            };
            f()
        };

        let should_flush = {
            let inner = self.inner.borrow();
            inner.batch_depth == 0 && !inner.flushing && !inner.pending_effects.is_empty()
        };
        if should_flush {
            self.flush_effects();
        }

        result
    }

    /// Number of currently live signals (useful for diagnostics and tests).
    pub fn live_signal_count(&self) -> usize {
        self.inner.borrow().signals.len_alive()
    }

    /// Number of currently live effects (useful for diagnostics and tests).
    pub fn live_effect_count(&self) -> usize {
        self.inner.borrow().effects.len_alive()
    }

    /// Number of currently live scopes (useful for diagnostics and tests).
    pub fn live_scope_count(&self) -> usize {
        self.inner.borrow().scopes.len_alive()
    }

    fn flush_effects(&self) {
        {
            let mut inner = self.inner.borrow_mut();
            if inner.flushing {
                return;
            }
            inner.flushing = true;
        }

        let _flush_guard = FlushGuard {
            inner: self.inner.clone(),
        };

        for _ in 0..MAX_FLUSH_ITERATIONS {
            let next_id = {
                let mut inner = self.inner.borrow_mut();
                let id = inner.pending_effects.pop_front();
                if let Some(id) = id {
                    inner.pending_set.remove(&id);
                }
                id
            };

            match next_id {
                Some(id) => self.run_effect_now(id),
                None => return,
            }
        }

        // Clear any leftover cyclic effects to avoid wedging the runtime.
        let mut inner = self.inner.borrow_mut();
        inner.pending_effects.clear();
        inner.pending_set.clear();
    }

    fn run_effect_now(&self, id: EffectId) {
        let callback_opt: Option<Rc<dyn Fn()>> = {
            let mut inner = self.inner.borrow_mut();
            let deps = match inner.effects.get_mut(id.0) {
                Some(e) => std::mem::take(&mut e.dependencies),
                None => return,
            };

            for signal_id in deps {
                if let Some(signal) = inner.signals.get_mut(signal_id.0) {
                    signal.subscribers.retain(|e| *e != id);
                }
            }

            let callback = inner.effects.get(id.0).map(|e| e.callback.clone());
            if callback.is_some() {
                inner.effect_stack.push(Some(id));
            }
            callback
        };

        if let Some(callback) = callback_opt {
            let _guard = EffectStackGuard {
                inner: self.inner.clone(),
            };
            callback();
        }
    }
}

impl Default for ReactiveRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl Scope {
    /// Get this scope's identifier.
    pub fn id(&self) -> ScopeId {
        self.id
    }

    /// Borrow the underlying reactive runtime.
    pub fn runtime(&self) -> &ReactiveRuntime {
        &self.runtime
    }

    /// Create a nested child scope owned by this scope.
    pub fn create_child(&self) -> Scope {
        self.runtime.create_child_scope(self.id)
    }

    /// Register a cleanup closure to run when this scope is disposed.
    pub fn on_cleanup(&self, f: impl FnOnce() + 'static) {
        let mut inner = self.runtime.inner.borrow_mut();
        if let Some(scope_node) = inner.scopes.get_mut(self.id.0) {
            scope_node.cleanups.push(Box::new(f));
        }
    }

    /// Dispose this scope and all its descendants.
    pub fn dispose(&self) {
        self.runtime.dispose_scope(self.id);
    }

    /// Create a signal owned by this scope.
    pub fn create_signal<T: 'static>(&self, initial: T) -> Signal<T> {
        self.create_signal_inner(Some(Box::new(initial)))
    }

    fn create_signal_inner<T: 'static>(&self, initial: Option<Box<dyn Any>>) -> Signal<T> {
        let mut inner = self.runtime.inner.borrow_mut();
        let key = inner.signals.insert(SignalNode {
            value: initial,
            subscribers: Vec::new(),
            scope: self.id,
        });
        let id = SignalId(key);
        if let Some(scope_node) = inner.scopes.get_mut(self.id.0) {
            scope_node.signals.push(id);
        }
        Signal {
            id,
            runtime: self.runtime.downgrade(),
            root_scope: self.runtime.root_scope,
            _marker: PhantomData,
        }
    }

    /// Create a derived value (memo) in this scope.
    ///
    /// Computes `f` exactly once during initialization while tracking its
    /// reactive dependencies.
    pub fn create_memo<T: 'static>(&self, f: impl Fn() -> T + 'static) -> Memo<T> {
        let signal = self.create_signal_inner::<T>(None);
        let f_rc: Rc<dyn Fn() -> T> = Rc::new(f);
        let signal_clone = signal.clone();
        let effect = self.create_effect(move || {
            let value = f_rc();
            signal_clone.set(value);
        });
        Memo {
            signal,
            _effect: effect,
            _marker: PhantomData,
        }
    }

    /// Create a derived value (memo) that only notifies downstream subscribers
    /// when the computed value actually changes (`PartialEq`).
    pub fn create_memo_eq<T: PartialEq + 'static>(&self, f: impl Fn() -> T + 'static) -> Memo<T> {
        let signal = self.create_signal_inner::<T>(None);
        let f_rc: Rc<dyn Fn() -> T> = Rc::new(f);
        let signal_clone = signal.clone();
        let effect = self.create_effect(move || {
            let value = f_rc();
            signal_clone.set_if_changed(value);
        });
        Memo {
            signal,
            _effect: effect,
            _marker: PhantomData,
        }
    }

    /// Create an effect owned by this scope and run it once immediately.
    pub fn create_effect(&self, f: impl Fn() + 'static) -> EffectHandle {
        let id = {
            let mut inner = self.runtime.inner.borrow_mut();
            let callback: Rc<dyn Fn()> = Rc::new(f);
            let key = inner.effects.insert(EffectNode {
                callback,
                dependencies: Vec::new(),
                scope: self.id,
            });
            let id = EffectId(key);
            if let Some(scope_node) = inner.scopes.get_mut(self.id.0) {
                scope_node.effects.push(id);
            }
            id
        };

        // Run once for initial dependency collection.
        self.runtime.run_effect_now(id);

        EffectHandle {
            id,
            runtime: self.runtime.downgrade(),
        }
    }
}

impl<T: 'static> Signal<T> {
    fn upgrade_runtime(&self) -> Option<Rc<RefCell<RuntimeInner>>> {
        self.runtime.upgrade()
    }

    fn runtime_rc(&self) -> Rc<RefCell<RuntimeInner>> {
        self.runtime
            .upgrade()
            .expect("ReactiveRuntime has been dropped")
    }

    /// Returns true if the runtime is alive and this signal has not been disposed.
    pub fn is_alive(&self) -> bool {
        self.upgrade_runtime()
            .map(|r| r.borrow().signals.contains(self.id.0))
            .unwrap_or(false)
    }

    /// Get the current value by copy, tracking a reactive dependency if inside an effect.
    pub fn get(&self) -> T
    where
        T: Copy,
    {
        self.try_get().expect("signal has been disposed")
    }

    /// Try to get the current value by copy, returning `None` if disposed.
    pub fn try_get(&self) -> Option<T>
    where
        T: Copy,
    {
        let runtime = self.upgrade_runtime()?;
        let mut inner = runtime.borrow_mut();
        if !inner.signals.contains(self.id.0) {
            return None;
        }
        inner.track_signal(self.id);
        let node = inner.signals.get(self.id.0)?;
        let value = node
            .value
            .as_ref()?
            .downcast_ref::<T>()
            .expect("signal type mismatch in get");
        Some(*value)
    }

    /// Get the current value by clone, tracking a reactive dependency if inside an effect.
    pub fn get_cloned(&self) -> T
    where
        T: Clone,
    {
        self.try_get_cloned().expect("signal has been disposed")
    }

    /// Try to get the current value by clone, returning `None` if disposed.
    pub fn try_get_cloned(&self) -> Option<T>
    where
        T: Clone,
    {
        let runtime = self.upgrade_runtime()?;
        let mut inner = runtime.borrow_mut();
        if !inner.signals.contains(self.id.0) {
            return None;
        }
        inner.track_signal(self.id);
        let node = inner.signals.get(self.id.0)?;
        let value = node
            .value
            .as_ref()?
            .downcast_ref::<T>()
            .expect("signal type mismatch in get_cloned");
        Some(value.clone())
    }

    /// Call the closure with a cloned snapshot of the current value (tracking dependency).
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R
    where
        T: Clone,
    {
        let value = self.get_cloned();
        f(&value)
    }

    /// Call the closure with a cloned snapshot without subscribing the active effect.
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R
    where
        T: Clone,
    {
        let runtime = self.runtime_rc();
        let value = {
            let inner = runtime.borrow();
            let node = inner
                .signals
                .get(self.id.0)
                .expect("signal has been disposed");
            node.value
                .as_ref()
                .expect("signal uninitialized")
                .downcast_ref::<T>()
                .expect("signal type mismatch in with_untracked")
                .clone()
        };
        f(&value)
    }

    /// Set the signal to a new value and schedule dependent effects.
    ///
    /// Silently does nothing if the runtime or owning scope has been disposed.
    pub fn set(&self, value: T) {
        let Some(runtime) = self.upgrade_runtime() else {
            return;
        };

        let should_flush = {
            let mut inner = runtime.borrow_mut();
            let Some(node) = inner.signals.get_mut(self.id.0) else {
                return;
            };
            let was_uninitialized = node.value.is_none();
            node.value = Some(Box::new(value));
            if was_uninitialized {
                false
            } else {
                let subscribers = node.subscribers.clone();
                inner.enqueue_effects(subscribers);
                inner.batch_depth == 0 && !inner.flushing && !inner.pending_effects.is_empty()
            }
        };

        if should_flush {
            let rt = ReactiveRuntime::from_inner(runtime, self.root_scope);
            rt.flush_effects();
        }
    }

    /// Set the signal only if the new value differs from the current value.
    ///
    /// Returns `true` if the value changed and dependents were notified.
    pub fn set_if_changed(&self, value: T) -> bool
    where
        T: PartialEq,
    {
        let Some(runtime) = self.upgrade_runtime() else {
            return false;
        };

        let (changed, should_flush) = {
            let mut inner = runtime.borrow_mut();
            let Some(node) = inner.signals.get_mut(self.id.0) else {
                return false;
            };
            if let Some(existing) = node.value.as_ref().and_then(|v| v.downcast_ref::<T>()) {
                if existing == &value {
                    return false;
                }
            }
            let was_uninitialized = node.value.is_none();
            node.value = Some(Box::new(value));
            if was_uninitialized {
                (true, false)
            } else {
                let subscribers = node.subscribers.clone();
                inner.enqueue_effects(subscribers);
                (
                    true,
                    inner.batch_depth == 0 && !inner.flushing && !inner.pending_effects.is_empty(),
                )
            }
        };

        if should_flush {
            let rt = ReactiveRuntime::from_inner(runtime, self.root_scope);
            rt.flush_effects();
        }

        changed
    }

    /// Mutate the signal's inner value in place and schedule dependent effects.
    ///
    /// Releases the runtime borrow while `f` executes so `f` can safely read
    /// other signals (e.g. `count.update(|n| *n += step.get())`) without hitting
    /// a `RefCell` re-entrancy panic.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let Some(runtime) = self.upgrade_runtime() else {
            return;
        };

        let mut boxed = {
            let mut inner = runtime.borrow_mut();
            let Some(node) = inner.signals.get_mut(self.id.0) else {
                return;
            };
            match node.value.take() {
                Some(v) => v,
                None => return,
            }
        };

        // Ensure `boxed` is placed back into the signal slot even if `f` panics.
        struct RestoreGuard {
            runtime: Rc<RefCell<RuntimeInner>>,
            id: SignalId,
            boxed: Option<Box<dyn Any>>,
        }
        impl Drop for RestoreGuard {
            fn drop(&mut self) {
                if let Some(val) = self.boxed.take() {
                    if let Ok(mut inner) = self.runtime.try_borrow_mut() {
                        if let Some(node) = inner.signals.get_mut(self.id.0) {
                            node.value = Some(val);
                        }
                    }
                }
            }
        }

        let mut guard = RestoreGuard {
            runtime: runtime.clone(),
            id: self.id,
            boxed: Some(boxed),
        };

        {
            let value_ref = guard
                .boxed
                .as_mut()
                .unwrap()
                .downcast_mut::<T>()
                .expect("signal type mismatch in update");
            f(value_ref);
        }

        boxed = guard.boxed.take().unwrap();
        drop(guard);

        let should_flush = {
            let mut inner = runtime.borrow_mut();
            let Some(node) = inner.signals.get_mut(self.id.0) else {
                return;
            };
            node.value = Some(boxed);

            let subscribers = node.subscribers.clone();
            inner.enqueue_effects(subscribers);
            inner.batch_depth == 0 && !inner.flushing && !inner.pending_effects.is_empty()
        };

        if should_flush {
            let rt = ReactiveRuntime::from_inner(runtime, self.root_scope);
            rt.flush_effects();
        }
    }

    /// Create a memo derived from this signal in the currently active scope.
    pub fn map<U: 'static>(&self, f: impl Fn(&T) -> U + 'static) -> Memo<U>
    where
        T: Clone,
    {
        let this = self.clone();
        let rt = ReactiveRuntime::from_inner(this.runtime_rc(), self.root_scope);
        let scope = rt.current_scope();
        scope.create_memo(move || {
            let value = this.get_cloned();
            f(&value)
        })
    }

    /// Create an equality-checked memo derived from this signal in the current scope.
    pub fn map_eq<U: PartialEq + 'static>(&self, f: impl Fn(&T) -> U + 'static) -> Memo<U>
    where
        T: Clone,
    {
        let this = self.clone();
        let rt = ReactiveRuntime::from_inner(this.runtime_rc(), self.root_scope);
        let scope = rt.current_scope();
        scope.create_memo_eq(move || {
            let value = this.get_cloned();
            f(&value)
        })
    }
}

impl<T: 'static> Memo<T> {
    /// Get the memo's current value by copy.
    pub fn get(&self) -> T
    where
        T: Copy,
    {
        self.signal.get()
    }

    /// Get the memo's current value by clone.
    pub fn get_cloned(&self) -> T
    where
        T: Clone,
    {
        self.signal.get_cloned()
    }

    /// Call the closure with a cloned value of the memo.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R
    where
        T: Clone,
    {
        self.signal.with(f)
    }

    /// Derive another memo from this memo in the currently active scope.
    pub fn map<U: 'static>(&self, f: impl Fn(&T) -> U + 'static) -> Memo<U>
    where
        T: Clone,
    {
        self.signal.map(f)
    }

    /// Returns true if this memo is still alive.
    pub fn is_alive(&self) -> bool {
        self.signal.is_alive() && self._effect.is_alive()
    }
}

impl RuntimeInner {
    fn track_signal(&mut self, signal_id: SignalId) {
        let Some(effect_id) = self.effect_stack.last().copied().flatten() else {
            return;
        };

        let Some(effect) = self.effects.get_mut(effect_id.0) else {
            return;
        };

        if !effect.dependencies.contains(&signal_id) {
            effect.dependencies.push(signal_id);
            if let Some(signal) = self.signals.get_mut(signal_id.0) {
                if !signal.subscribers.contains(&effect_id) {
                    signal.subscribers.push(effect_id);
                }
            }
        }
    }

    fn enqueue_effects(&mut self, effects: Vec<EffectId>) {
        for id in effects {
            if self.effects.contains(id.0) && self.pending_set.insert(id) {
                self.pending_effects.push_back(id);
            }
        }
    }

    fn remove_effect(&mut self, id: EffectId) {
        let Some(effect) = self.effects.remove(id.0) else {
            return;
        };
        for signal_id in effect.dependencies {
            if let Some(signal) = self.signals.get_mut(signal_id.0) {
                signal.subscribers.retain(|e| *e != id);
            }
        }
        if let Some(scope) = self.scopes.get_mut(effect.scope.0) {
            scope.effects.retain(|e| *e != id);
        }
        self.pending_set.remove(&id);
    }

    fn dispose_scope_recursive(&mut self, scope: ScopeId) -> Vec<Box<dyn FnOnce()>> {
        let mut all_cleanups = Vec::new();
        self.dispose_scope_into(scope, &mut all_cleanups);
        all_cleanups
    }

    fn dispose_scope_into(&mut self, scope: ScopeId, cleanups_out: &mut Vec<Box<dyn FnOnce()>>) {
        let Some(node) = self.scopes.remove(scope.0) else {
            return;
        };

        // Detach from parent if parent is still alive.
        if let Some(parent_id) = node.parent {
            if let Some(parent_node) = self.scopes.get_mut(parent_id.0) {
                parent_node.children.retain(|c| *c != scope);
            }
        }

        // Dispose children first (bottom-up).
        for child in node.children {
            self.dispose_scope_into(child, cleanups_out);
        }

        // Remove all effects owned by this scope and detach them from signals.
        for effect_id in node.effects {
            if let Some(effect) = self.effects.remove(effect_id.0) {
                for signal_id in effect.dependencies {
                    if let Some(signal) = self.signals.get_mut(signal_id.0) {
                        signal.subscribers.retain(|e| *e != effect_id);
                    }
                }
            }
            self.pending_set.remove(&effect_id);
        }

        // Remove all signals owned by this scope.
        for signal_id in node.signals {
            if let Some(sig) = self.signals.remove(signal_id.0) {
                let _ = sig.scope;
            }
        }

        // Collect cleanups (LIFO order within scope).
        for cleanup in node.cleanups.into_iter().rev() {
            cleanups_out.push(cleanup);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn signal_get_set() {
        let rt = ReactiveRuntime::new();
        let count = rt.create_signal(0i32);
        assert_eq!(count.get(), 0);
        count.set(1);
        assert_eq!(count.get(), 1);
        count.update(|v| *v += 2);
        assert_eq!(count.get(), 3);
    }

    #[test]
    fn effect_reacts_to_signal_changes() {
        let rt = ReactiveRuntime::new();
        let count = rt.create_signal(0i32);
        let sum = rt.create_signal(0i32);

        let _effect = {
            let count = count.clone();
            let sum = sum.clone();
            rt.create_effect(move || {
                let v = count.get();
                sum.set(v * 2);
            })
        };

        assert_eq!(sum.get(), 0);
        count.set(1);
        assert_eq!(sum.get(), 2);
        count.set(3);
        assert_eq!(sum.get(), 6);
    }

    #[test]
    fn batch_merges_effect_runs() {
        let rt = ReactiveRuntime::new();
        let a = rt.create_signal(0i32);
        let b = rt.create_signal(0i32);
        let runs = Rc::new(Cell::new(0));
        let sum = rt.create_signal(0i32);

        let _effect = {
            let a = a.clone();
            let b = b.clone();
            let sum = sum.clone();
            let runs = runs.clone();
            rt.create_effect(move || {
                runs.set(runs.get() + 1);
                sum.set(a.get() + b.get());
            })
        };

        assert_eq!(runs.get(), 1);
        assert_eq!(sum.get(), 0);

        rt.batch(|| {
            a.set(1);
            b.set(2);
        });

        assert_eq!(runs.get(), 2);
        assert_eq!(sum.get(), 3);
    }

    #[test]
    fn memo_runs_once_on_init_and_tracks() {
        let rt = ReactiveRuntime::new();
        let count = rt.create_signal(1i32);
        let compute_calls = Rc::new(Cell::new(0));

        let double = {
            let count = count.clone();
            let compute_calls = compute_calls.clone();
            rt.create_memo_eq(move || {
                compute_calls.set(compute_calls.get() + 1);
                count.get() * 2
            })
        };

        assert_eq!(compute_calls.get(), 1);
        assert_eq!(double.get(), 2);

        let downstream_runs = Rc::new(Cell::new(0));
        let _eff = {
            let double = double.clone();
            let downstream_runs = downstream_runs.clone();
            rt.create_effect(move || {
                let _ = double.get();
                downstream_runs.set(downstream_runs.get() + 1);
            })
        };
        assert_eq!(downstream_runs.get(), 1);

        // Setting same value on count still recomputes memo, but memo_eq skips downstream.
        count.set(1);
        assert_eq!(compute_calls.get(), 2);
        assert_eq!(downstream_runs.get(), 1);

        count.set(2);
        assert_eq!(double.get(), 4);
        assert_eq!(downstream_runs.get(), 2);
    }

    #[test]
    fn nested_effects_preserve_outer_tracking() {
        let rt = ReactiveRuntime::new();
        let a = rt.create_signal(1i32);
        let b = rt.create_signal(10i32);
        let outer_runs = Rc::new(Cell::new(0));
        let inner_created = Rc::new(Cell::new(false));

        let _outer = {
            let rt_inner = rt.clone();
            let a = a.clone();
            let b = b.clone();
            let outer_runs = outer_runs.clone();
            let inner_created = inner_created.clone();
            rt.create_effect(move || {
                outer_runs.set(outer_runs.get() + 1);
                let _va = a.get();
                if !inner_created.get() {
                    inner_created.set(true);
                    let _inner = rt_inner.create_effect(|| {});
                }
                // `b` is read AFTER the nested effect completes and MUST still be tracked!
                let _vb = b.get();
            })
        };

        assert_eq!(outer_runs.get(), 1);
        b.set(20);
        assert_eq!(outer_runs.get(), 2);
    }

    #[test]
    fn recursive_scope_disposal_and_slot_reclamation() {
        let rt = ReactiveRuntime::new();
        let root_sig = rt.create_signal(0i32);
        let base_signals = rt.live_signal_count();
        let base_effects = rt.live_effect_count();
        let base_scopes = rt.live_scope_count();

        let cleaned = Rc::new(Cell::new(0));
        let parent_scope = rt.create_child_scope(rt.root_scope().id());

        rt.with_scope(parent_scope.id(), || {
            let _local_sig = rt.create_signal(42);
            // Signal::map inside `with_scope` must attach to `parent_scope`, NOT root!
            let mapped = root_sig.map(|v| *v + 1);

            let child_scope = parent_scope.create_child();
            let cleaned_child = cleaned.clone();
            child_scope.on_cleanup(move || cleaned_child.set(cleaned_child.get() + 1));
            let _child_eff = child_scope.create_effect(move || {
                let _ = mapped.get();
            });
        });

        let cleaned_parent = cleaned.clone();
        parent_scope.on_cleanup(move || cleaned_parent.set(cleaned_parent.get() + 10));

        assert!(rt.live_signal_count() > base_signals);
        assert!(rt.live_effect_count() > base_effects);
        assert_eq!(rt.live_scope_count(), base_scopes + 2);

        rt.dispose_scope(parent_scope.id());

        // Child cleanup (1) + parent cleanup (10) both ran; all signals/effects/scopes reclaimed.
        assert_eq!(cleaned.get(), 11);
        assert_eq!(rt.live_signal_count(), base_signals);
        assert_eq!(rt.live_effect_count(), base_effects);
        assert_eq!(rt.live_scope_count(), base_scopes);

        // Mutating root_sig afterwards must not crash or trigger disposed effects.
        root_sig.set(99);
        assert_eq!(root_sig.get(), 99);
    }

    #[test]
    fn untrack_skips_subscription() {
        let rt = ReactiveRuntime::new();
        let tracked = rt.create_signal(1i32);
        let untracked = rt.create_signal(10i32);
        let runs = Rc::new(Cell::new(0));

        let _eff = {
            let rt_inner = rt.clone();
            let tracked = tracked.clone();
            let untracked = untracked.clone();
            let runs = runs.clone();
            rt.create_effect(move || {
                runs.set(runs.get() + 1);
                let _ = tracked.get();
                let _ = rt_inner.untrack(|| untracked.get());
            })
        };

        assert_eq!(runs.get(), 1);
        untracked.set(20);
        assert_eq!(runs.get(), 1);
        tracked.set(2);
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn update_allows_reading_other_signals_inside_closure() {
        let rt = ReactiveRuntime::new();
        let total = rt.create_signal(10i32);
        let step = rt.create_signal(5i32);

        total.update(|n| *n += step.get());
        assert_eq!(total.get(), 15);
    }
}
