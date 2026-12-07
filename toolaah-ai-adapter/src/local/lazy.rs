//! CR-083 (ADR-025): the `local` chain step with its address picked on first
//! use, so the binary starts with no Qwen and no `toolaah-qwen` lookup.
//!
//! The first `call` runs `select_addr` (override, compose name if it resolves,
//! `NATIVE_ADDR`) off the async workers, once per instance, and caches a
//! `LocalChainStep` on that address for every later call. A chain without
//! `local` never reaches this step, so it never triggers the lookup.

use std::ffi::OsString;
use std::sync::Arc;

use tokio::sync::OnceCell;
use toolaah_ports::{Clock, ExtractRequest, Mono};

use super::{HyperTransport, LocalChainStep, LocalConfig, LocalProvider, Transport, select_addr};
use crate::chain::{self, CallFailure, CallFuture, ChainProvider, PromptSource};

/// Answers whether the compose name resolves (`compose_present` in production).
pub type Resolver = Arc<dyn Fn() -> bool + Send + Sync>;

/// The `local` step, built on its address at the first call.
#[derive(Clone)]
pub struct LazyLocalStep {
    override_value: Option<OsString>,
    resolver: Resolver,
    model: String,
    clock: Arc<dyn Clock>,
    prompts: Arc<dyn PromptSource>,
    transport: Arc<dyn Transport>,
    step: Arc<OnceCell<LocalChainStep>>,
}

impl LazyLocalStep {
    /// A step using the real `hyper` transport. `override_value` is
    /// `TOOLAAH_QWEN_ADDR`, already checked by `select_addr`. Calls nothing.
    pub fn new(
        override_value: Option<OsString>,
        resolver: impl Fn() -> bool + Send + Sync + 'static,
        model: String,
        clock: Arc<dyn Clock>,
        prompts: Arc<dyn PromptSource>,
    ) -> LazyLocalStep {
        LazyLocalStep::with_transport(
            override_value,
            resolver,
            model,
            clock,
            prompts,
            Arc::new(HyperTransport),
        )
    }

    /// A step using `transport` (tests pass a fake). Calls nothing.
    pub fn with_transport(
        override_value: Option<OsString>,
        resolver: impl Fn() -> bool + Send + Sync + 'static,
        model: String,
        clock: Arc<dyn Clock>,
        prompts: Arc<dyn PromptSource>,
        transport: Arc<dyn Transport>,
    ) -> LazyLocalStep {
        LazyLocalStep {
            override_value,
            resolver: Arc::new(resolver),
            model,
            clock,
            prompts,
            transport,
            step: Arc::new(OnceCell::new()),
        }
    }

    /// The cached step, picking the address on the first call. A lookup that
    /// cannot run (or a refused override) is `Error` and is not cached.
    async fn step(&self) -> Result<&LocalChainStep, CallFailure> {
        self.step
            .get_or_try_init(|| async {
                let value = self.override_value.clone();
                let resolver = Arc::clone(&self.resolver);
                let addr = tokio::task::spawn_blocking(move || {
                    select_addr(value.as_deref(), || resolver())
                })
                .await
                .map_err(|_| CallFailure::Error)?
                .map_err(|_| CallFailure::Error)?;
                let provider = LocalProvider::with_transport(
                    LocalConfig {
                        addr,
                        model: self.model.clone(),
                    },
                    Arc::clone(&self.clock),
                    Arc::clone(&self.transport),
                );
                Ok(LocalChainStep::new(provider, Arc::clone(&self.prompts)))
            })
            .await
    }
}

impl ChainProvider for LazyLocalStep {
    fn kind(&self) -> chain::ProviderKind {
        chain::ProviderKind::Local
    }

    fn call(&self, req: &ExtractRequest, deadline: Mono) -> CallFuture {
        let this = self.clone();
        let req = req.clone();
        Box::pin(async move { this.step().await?.call(&req, deadline).await })
    }
}
