//! Declarative `define_engine_commands!` macro generating [`super::command::EngineCommand`],
//! per-group [`super::CommandSpec`] slices, and single-point wire/path-policy dispatch.

macro_rules! define_engine_commands {
    (@shortcut) => { "" };
    (@shortcut $shortcut:expr) => { $shortcut };

    (@schema $params:ty) => { $crate::cmd::params::command_schema::<$params> };
    (@schema $params:ty, $schema:expr) => { $schema };

    (@path_access none, $p:ident, $policy:ident, $doc:ident) => {{
        let _ = ($p, $policy, $doc);
        Ok(())
    }};
    (@path_access opt_read($field:ident), $p:ident, $policy:ident, $doc:ident) => {{
        let _ = $doc;
        $policy.enforce_opt_path_string_read(stringify!($field), &mut $p.$field)
    }};
    (@path_access opt_write($field:ident), $p:ident, $policy:ident, $doc:ident) => {{
        let _ = $doc;
        $policy.enforce_opt_path_string_write(stringify!($field), &mut $p.$field)
    }};
    (@path_access custom, $p:ident, $policy:ident, $doc:ident) => {
        CommandPathAccess::enforce_path_policy($p, $policy, $doc)
    };

    (@preview_only $p:ident) => {{
        let _ = $p;
        false
    }};
    (@preview_only $p:ident, true) => {
        matches!($p.preview_only, Some(true))
    };

    (
        $(
            group $group:expr => $specs_const:ident {
                $(
                    $variant:ident => {
                        id: $id:literal,
                        params: $params:ty,
                        exec: $exec:path,
                        path_access: $path_kind:ident $(($path_arg:ident))?,
                        label: $label:expr,
                        menu_path: $menu_path:expr,
                        $(shortcut: $shortcut:expr,)?
                        summary: $summary:expr,
                        beginner: $beginner:expr,
                        effects: $effects:expr,
                        $(input_schema: $input_schema:expr,)?
                        enabled: $enabled:expr,
                        $(preview_only: $preview_only:tt,)?
                    }
                ),* $(,)?
            }
        )*
    ) => {
        #[allow(non_upper_case_globals)]
        mod generated_specs {
            use super::*;
            $(
                $(
                    pub(super) const $variant: CommandSpec = CommandSpec {
                        id: $id,
                        label: $label,
                        menu_path: $menu_path,
                        shortcut: define_engine_commands!(@shortcut $($shortcut)?),
                        summary: $summary,
                        beginner: $beginner,
                        group: $group,
                        effects: $effects,
                        input_schema: define_engine_commands!(@schema $params $(, $input_schema)?),
                        enabled: $enabled,
                        run: |ctx, raw| EngineCommand::decode_wire_with_spec(&generated_specs::$variant, raw)?.execute(ctx),
                    };
                )*
            )*
        }

        $(
            pub(crate) const $specs_const: &[CommandSpec] = &[
                $(
                    generated_specs::$variant,
                )*
            ];
        )*

        /// Typed representation of every registered CurveBook engine command.
        ///
        /// Both the JSON wire path ([`crate::Session::execute`]) and the typed in-process path
        /// ([`crate::Session::execute_typed`]) converge onto this enum before enforcing
        /// [`ExternalPathPolicy`], transactional undo/rollback, panic guards, and command execution.
        #[derive(Debug, Clone)]
        pub enum EngineCommand {
            $(
                $(
                    $variant($params),
                )*
            )*
        }

        impl PartialEq for EngineCommand {
            fn eq(&self, other: &Self) -> bool {
                self.command_id() == other.command_id() && self.to_wire_json().ok() == other.to_wire_json().ok()
            }
        }

        impl EngineCommand {
            /// All registered [`CommandSpec`] definitions generated from this unified table.
            pub const ALL_SPECS: &'static [CommandSpec] = &[
                $(
                    $(
                        generated_specs::$variant,
                    )*
                )*
            ];

            /// All canonical command IDs covered by [`EngineCommand`].
            pub const ALL_COMMAND_IDS: &'static [&'static str] = &[
                $(
                    $(
                        $id,
                    )*
                )*
            ];

            /// Return the canonical dot-delimited command identifier for this command.
            #[must_use]
            pub const fn command_id(&self) -> &'static str {
                match self {
                    $(
                        $(
                            Self::$variant(_) => $id,
                        )*
                    )*
                }
            }

            /// Return the compile-time [`CommandSpec`] for this command.
            #[must_use]
            pub const fn spec(&self) -> &'static CommandSpec {
                match self {
                    $(
                        $(
                            Self::$variant(_) => &generated_specs::$variant,
                        )*
                    )*
                }
            }

            /// Decode a JSON wire parameter payload into a typed [`EngineCommand`] using the
            /// command's registered JSON Schema (reporting RFC-6901 pointer errors).
            ///
            /// # Errors
            /// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `command_id` is unknown, or
            /// [`ErrorCode::BadInput`] if schema validation or deserialization fails.
            pub fn decode_wire(command_id: &str, raw: Value) -> Result<Self, EngineError> {
                let spec = registry().get(command_id).ok_or_else(|| super::unknown_command_error(command_id))?;
                Self::decode_wire_with_spec(spec, raw)
            }

            /// Decode a JSON wire parameter payload using an already-resolved [`CommandSpec`].
            pub(crate) fn decode_wire_with_spec(spec: &CommandSpec, raw: Value) -> Result<Self, EngineError> {
                match spec.id {
                    $(
                        $(
                            $id => {
                                static SCHEMA: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
                                let schema = SCHEMA.get_or_init(|| (spec.input_schema)());
                                Ok(Self::$variant(parse_params::<$params>(schema, raw)?))
                            }
                        )*
                    )*
                    other => Err(super::unknown_command_error(other)),
                }
            }

            /// Serialize this typed command's parameters into canonical wire JSON suitable for
            /// `ops.journal` recording and deterministic replay.
            ///
            /// # Errors
            /// Returns [`EngineError`] with [`ErrorCode::InternalError`] if serialization fails.
            pub fn to_wire_json(&self) -> Result<Value, EngineError> {
                let res = match self {
                    $(
                        $(
                            Self::$variant(p) => serde_json::to_value(p),
                        )*
                    )*
                };
                res.map_err(|err| {
                    EngineError::with_code(ErrorCode::InternalError, format!("failed serializing `{}` to wire JSON: {err}", self.command_id()))
                })
            }

            /// Enforce [`ExternalPathPolicy`] once on this typed command's file-touching parameters.
            ///
            /// # Errors
            /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] or [`ErrorCode::BadInput`]
            /// when any filesystem path parameter violates `policy`.
            pub(crate) fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, doc: &ProjectDocument) -> Result<(), EngineError> {
                match self {
                    $(
                        $(
                            Self::$variant(p) => define_engine_commands!(@path_access $path_kind $(($path_arg))?, p, policy, doc),
                        )*
                    )*
                }
            }

            /// Return `true` when this command carries an explicit `preview_only: true` request flag.
            #[must_use]
            pub const fn is_preview_only_request(&self) -> bool {
                match self {
                    $(
                        $(
                            Self::$variant(p) => define_engine_commands!(@preview_only p $(, $preview_only)?),
                        )*
                    )*
                }
            }

            /// Execute this typed command against `ctx`.
            pub(crate) fn execute(self, ctx: &mut Ctx<'_>) -> Result<CommandOutcome, EngineError> {
                match self {
                    $(
                        $(
                            Self::$variant(p) => $exec(ctx, p),
                        )*
                    )*
                }
            }
        }
    };
}
