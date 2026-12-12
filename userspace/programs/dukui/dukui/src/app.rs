// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app: its ID and its models (section 7.6 of the design). Its windows
//! and `launch` come with the first window (PR 2e).

use std::any::TypeId;

use crate::DateTime;
use crate::log;
use crate::model::Model;
use crate::rng::Rng;
use crate::runtime::Runtime;

/// An app being described in `main`: its ID and the models it holds.
pub struct App {
    id: String,
    models: Vec<(TypeId, MakeModel)>,
}

/// Makes one of the app's models in its runtime.
type MakeModel = Box<dyn FnOnce(&mut Runtime)>;

impl App {
    /// An app whose ID is `id`, in reverse-DNS form: `org.dukovo.notes`.
    #[must_use]
    pub fn new(id: &str) -> App {
        App { id: id.to_owned(), models: Vec::new() }
    }

    /// Holds `model` as the app's one model of its type, in memory.
    #[must_use]
    pub fn model<M: Model>(self, model: M) -> App {
        self.model_with(move || model)
    }

    /// Makes the app's one model of its type with `make` when the app
    /// starts, inside the app, for a model that reads the app's folders.
    ///
    /// # Panics
    ///
    /// If the app has a model of that type already.
    #[must_use]
    pub fn model_with<M: Model>(mut self, make: impl FnOnce() -> M + 'static) -> App {
        let name = std::any::type_name::<M>();
        assert!(
            !self.models.iter().any(|(model, _)| *model == TypeId::of::<M>()),
            "the app has a model of type {name} already; one made more than once is made with `Shared::new`"
        );
        self.models.push((
            TypeId::of::<M>(),
            Box::new(move |runtime: &mut Runtime| runtime.add_app_model(make())),
        ));
        self
    }

    /// Starts the app's runtime on this thread: its models are made and
    /// started, in the order `main` gave them.
    pub(crate) fn start(self, clock: Box<dyn FnMut() -> DateTime>, rng: Rng) -> Runtime {
        log::name_app(&self.id);
        let mut runtime = Runtime::new(clock, rng);
        for (_, make) in self.models {
            make(&mut runtime);
        }
        runtime
    }

    /// Starts the app with the system's clock and random bytes.
    #[expect(
        dead_code,
        reason = "`launch` starts an app from PR 2e on; tests start one with `start`"
    )]
    pub(crate) fn start_on_system(self) -> Runtime {
        self.start(Box::new(DateTime::now), Rng::from_system())
    }
}
