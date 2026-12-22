//! Safe blocking executor (`std::task::Wake` + `Condvar`) and `wgpu` error-scope guard.

use std::future::Future;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Wake, Waker};

struct NotifyWaker {
    ready: Mutex<bool>,
    cvar: Condvar,
}

impl NotifyWaker {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ready: Mutex::new(false),
            cvar: Condvar::new(),
        })
    }

    fn wait(&self) {
        let mut guard = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        while !*guard {
            guard = self.cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        *guard = false;
    }
}

impl Wake for NotifyWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let mut guard = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        *guard = true;
        drop(guard);
        self.cvar.notify_one();
    }
}

pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let notifier = NotifyWaker::new();
    let waker = Waker::from(Arc::clone(&notifier));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => notifier.wait(),
        }
    }
}

/// Ensures a pushed `wgpu::ErrorScopeGuard` is always popped even on early exit.
pub(crate) struct ErrorScopeGuard {
    scope: Option<wgpu::ErrorScopeGuard>,
}

impl ErrorScopeGuard {
    pub(crate) fn push(device: &wgpu::Device, filter: wgpu::ErrorFilter) -> Self {
        Self {
            scope: Some(device.push_error_scope(filter)),
        }
    }

    pub(crate) fn pop(mut self) -> Option<wgpu::Error> {
        self.scope.take().and_then(|scope| block_on(scope.pop()))
    }
}

impl Drop for ErrorScopeGuard {
    fn drop(&mut self) {
        if let Some(scope) = self.scope.take() {
            let _ = block_on(scope.pop());
        }
    }
}
