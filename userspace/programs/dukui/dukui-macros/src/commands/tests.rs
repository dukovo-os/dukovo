// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use proc_macro2::TokenStream;
use syn::parse_quote;

use crate::common::{Context, Derived};

const NOTES: &str = "\
note-new = New Note
note-delete =
    .card = Delete { $notes-count ->
        [one] { $notes }
       *[other] { $notes-count } notes: { $notes }
    }
note-set-pinned = Pinned
    .undo = { $pinned ->
        [true] Pin Note
       *[false] Unpin Note
    }
note-set-title = Title
    .card = Rename { $note } to { $title }
note-open-recent = Open { $name }
    .title = Open Recent
note-empty-trash = Empty Trash
    .confirm = Delete the notes in the trash for good?
note-restore =
    .undo = Restore Notes
note-loaded = Loaded
note-save = Save
note-reply = Reply
note-zoom = Zoom
note-redo = Redo
note-comment = Comment
note-uncomment = Uncomment
note-record = Record
note-sort = Sort
note-open = Open
note-lock = Passphrase for { $note }
    .title = Passphrase
note-tell = Tell { $value }
    .title = Tell
";

fn expand(input: &syn::DeriveInput, context: &Context) -> syn::Result<TokenStream> {
    super::expand(input, context).and_then(Derived::whole)
}

fn derive(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    expand(input, &Context::for_tests(NOTES, None))
}

fn refusal(input: &syn::DeriveInput) -> String {
    derive(input).expect_err("the derive refuses it").to_string()
}

#[test]
fn a_group_writes_each_command_s_id_attributes_and_owner() {
    let tokens = derive(&parse_quote! {
        #[commands(prefix = "note", model = Library)]
        enum NoteCommand {
            /// Makes a new, empty note and answers with its ID.
            #[command(returns = NoteId)]
            New,
            /// Deletes notes.
            #[command(standard = Delete)]
            Delete { notes: Keys<NoteId> },
            /// Pins a note, or unpins it.
            #[command(shortcut = ["Ctrl+P", "Ctrl+Shift+P"])]
            SetPinned { note: NoteId, #[value] pinned: bool },
            /// Puts deleted notes back.
            #[command(internal)]
            Restore(Vec<Note>),
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    for expected in [
        r#"NoteCommand::New=>"note.new""#,
        r#"NoteCommand::SetPinned{note:_,pinned:_}=>"note.set-pinned""#,
        ".returns::<NoteId>()",
        r#".standard("edit.delete")"#,
        r#".shortcuts(&["Ctrl+P","Ctrl+Shift+P"])"#,
        "::dukui::Attributes::new().internal()",
        "impl::dukui::ModelCommandsforNoteCommand{typeModel=Library;}",
        "impl::dukui::__private::folder::OwnerPrefixforLibrary{constPREFIX:&'staticstr=\"note\";}",
        "fncommands_folder_holds_note_command()",
        "command_arg::<Keys<NoteId>>();",
    ] {
        assert!(tokens.contains(expected), "no `{expected}` in {tokens}");
    }
    assert!(
        !tokens.contains("command_arg::<Vec<Note>>"),
        "an internal field need not be a CommandArg"
    );
}

#[test]
fn the_schema_says_what_a_card_uses_and_names_a_message_an_id_hides() {
    let messages = "\
note-set-title = Title
    .card = { $loud ->
        [true] Rename { $note }!
       *[false] Rename { $note }
    }
";
    let input = parse_quote! {
        #[commands(prefix = "note")]
        enum NoteCommand {
            /// Changes a note's title.
            #[command(id = "retitle")]
            SetTitle {
                note: NoteId,
                /// The words to show in its place.
                title: String,
                loud: bool,
            },
        }
    };
    let tokens =
        expand(&input, &Context::for_tests(messages, None)).unwrap().to_string().replace(' ', "");
    let some = "::core::option::Option::Some";
    for expected in [
        format!("message:{some}(\"note-set-title\".to_owned())"),
        format!("description:{some}(\"Thewordstoshowinitsplace.\".to_owned())"),
        "placed:::std::vec![\"note\"],chosen_on:::std::vec![\"loud\"]".to_owned(),
    ] {
        assert!(tokens.contains(&expected), "no `{expected}` in {tokens}");
    }
}

#[test]
fn an_internal_command_with_a_shortcut_is_refused() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// The notes were read from disk.
            #[command(internal, shortcut = "Ctrl+L")]
            Loaded(Carried<Notes>),
        }
    });
    assert_eq!(
        error,
        "`Loaded` is internal, so `shortcut` would never run it. Remove `shortcut`, or `internal`."
    );
}

#[test]
fn an_internal_command_with_an_icon_is_refused() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            #[command(internal, icon = "pin")]
            Restore(Vec<Note>),
        }
    });
    assert_eq!(
        error,
        "`Restore` is internal, so `icon` would mean nothing. Remove `icon`, or `internal`."
    );
}

#[test]
fn a_view_command_that_loses_data_is_refused() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Empties the trash.
            #[command(view, destructive)]
            EmptyTrash,
        }
    });
    assert_eq!(
        error,
        "`EmptyTrash` is `view`: it changes only what the window shows, records no undo step and \
         keeps nothing, so `destructive` does not fit it. Remove `destructive`, or `view`."
    );
}

#[test]
fn a_standard_command_keeps_the_system_s_icon() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Deletes notes.
            #[command(standard = Delete, icon = "trash")]
            Delete { notes: Keys<NoteId> },
        }
    });
    assert!(error.starts_with("`Delete` is `standard`: it handles a standard command"), "{error}");
    assert!(error.ends_with("so `icon` does not fit it. Remove `icon`, or `standard`."), "{error}");
}

#[test]
fn a_command_s_icon_is_one_of_the_system_set() {
    let tokens = derive(&parse_quote! {
        enum NoteCommand {
            /// Saves the note.
            #[command(icon = "document-save")]
            Save,
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    assert!(tokens.contains(r#"Some("document-save".to_owned())"#), "{tokens}");
}

#[test]
fn an_icon_the_system_set_lacks_is_refused_with_the_names_that_contain_it() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Deletes a note.
            #[command(icon = "delete")]
            Remove,
        }
    });
    assert_eq!(
        error,
        "`delete` is not an icon of the system set, which \
         userspace/programs/dukui/dukui-render/icons/index.toml lists. \
         Did you mean `edit-delete`?"
    );
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Pins a note.
            #[command(icon = "thumbtack")]
            Pin,
        }
    });
    assert!(error.ends_with("index.toml lists."), "no names to offer: {error}");
}

#[test]
fn an_unknown_standard_command_is_refused() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Deletes notes.
            #[command(standard = Remove)]
            Delete { notes: Keys<NoteId> },
        }
    });
    assert_eq!(
        error,
        "`Remove` is not one of DukUI's standard commands, which dukui-reserved(7) lists"
    );
}

#[test]
fn a_global_shortcut_belongs_to_a_model_and_takes_no_arguments() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(global_shortcut = "Ctrl+Alt+S")]
            Save,
        }
    });
    assert!(error.starts_with("`NoteCommand::Save` is not a model's command"), "{error}");
    let error = refusal(&parse_quote! {
        #[commands(model = Library)]
        enum NoteCommand {
            /// Zooms.
            #[command(global_shortcut = "Ctrl+Alt+Z")]
            Zoom(f64),
        }
    });
    assert!(error.starts_with("`NoteCommand::Zoom` takes arguments"), "{error}");
    let talk: syn::DeriveInput = parse_quote! {
        #[commands(model = Library)]
        enum NoteCommand {
            /// Talks while the keys are held.
            #[command(global_shortcut = "Ctrl+Alt+Space")]
            Zoom(bool),
        }
    };
    assert!(derive(&talk).is_ok(), "a `bool` value is pressed and let go");
}

#[test]
fn a_bind_needs_a_value_to_fix() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(bind("Ctrl+1", 1))]
            Save,
        }
    });
    assert_eq!(
        error,
        "`NoteCommand::Save` sets no value, so `bind` has nothing to act on. Mark the field it \
         sets with `#[value]`, or remove `bind`."
    );
}

#[test]
fn a_range_holds_its_command_s_value_and_no_other_command() {
    let ranged = |range: Option<syn::ExprRange>| {
        let attribute = range.map(|range| quote::quote!(#[command(range = #range)]));
        derive(&parse_quote! {
            #[commands(prefix = "note", model = Library)]
            enum NoteCommand {
                /// Zooms a note in or out.
                #attribute
                Zoom { note: NoteId, #[value] scale: f64 },
                /// Saves the notes.
                Save,
            }
        })
        .unwrap()
        .to_string()
        .replace(' ', "")
    };
    let tokens = ranged(Some(parse_quote!(0.5..=4.0)));
    let numbers = "fnin_range(&self)->bool{matchself{NoteCommand::Zoom{note:f0,scale:f1}\
                   =>!(::dukui::__private::Value::holds_nan(f0)\
                   ||::dukui::__private::Value::holds_nan(f1))";
    let ranges = "&&::dukui::__private::in_range(f1,0.5..=4.0),_=>true,}}";
    let expected = format!("{numbers}{ranges}");
    assert!(tokens.contains(&expected), "no `{expected}` in {tokens}");
    let tokens = ranged(None);
    let expected = format!("{numbers},_=>true,}}}}");
    assert!(tokens.contains(&expected), "no `{expected}` in {tokens}");
}

#[test]
fn a_ranged_command_answers_its_bounds_as_floats() {
    let ranged = |range: Option<syn::ExprRange>| {
        let attribute = range.map(|range| quote::quote!(#[command(range = #range)]));
        derive(&parse_quote! {
            #[commands(prefix = "note", model = Library)]
            enum NoteCommand {
                /// Zooms a note in or out.
                #attribute
                Zoom { note: NoteId, #[value] scale: f64 },
                /// Saves the notes.
                Save,
            }
        })
        .unwrap()
        .to_string()
        .replace(' ', "")
    };
    let tokens = ranged(Some(parse_quote!(0.5..=4.0)));
    let expected = "fnvalue_range(&self)->::core::option::Option<::core::ops::RangeInclusive<f64>>\
                    {matchself{NoteCommand::Zoom{note:_,scale:_}=>::core::option::Option::Some(\
                    ::dukui::__private::float_range::<f64>(0.5..=4.0)),\
                    _=>::core::option::Option::None,}}";
    assert!(tokens.contains(expected), "no `{expected}` in {tokens}");
    assert!(!ranged(None).contains("fnvalue_range"), "a group with no range keeps the default");
}

#[test]
fn a_range_is_a_range_expression_not_a_string() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Sets the font size.
            #[command(range = "8..=72")]
            SetSize(u32),
        }
    });
    assert_eq!(error, "`range` takes a range of numbers, such as `range = 0.0..=1.0`");
}

#[test]
fn a_page_cannot_send_what_only_the_person_gives() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(bridge)]
            Save { file: FileRef },
        }
    });
    assert_eq!(
        error,
        "`#[command(bridge)]` cannot go on `NoteCommand::Save`, which carries a `FileRef` that \
         only the person can give. A page may ask only for what a client could."
    );
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(bridge, not_scriptable)]
            Save,
        }
    });
    assert!(error.starts_with("`Save` is `bridge`"), "{error}");
}

#[test]
fn always_ask_needs_a_script_to_ask_about() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(always_ask, not_scriptable)]
            Save,
        }
    });
    assert!(error.starts_with("`Save` is `always_ask`"), "{error}");
}

#[test]
fn a_command_that_sends_cannot_run_while_locked() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Sends a reply.
            #[command(while_locked, uses("mail.send"))]
            Reply,
        }
    });
    assert_eq!(
        error,
        "`Reply` uses `mail.send`, which sends data out of the app, so it cannot be \
         `while_locked`: anyone at a locked machine can press it. It waits for the unlock instead."
    );
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Sends a reply.
            #[command(while_locked, confirm)]
            Reply,
        }
    });
    assert!(error.starts_with("`Reply` is `while_locked`"), "{error}");
}

#[test]
fn uses_names_only_the_twelve_identifiers() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(uses("network"))]
            Save,
        }
    });
    assert!(
        error.starts_with(
            "`network` is not an app permission `uses` can name. It names these: `network.outbound`"
        ),
        "{error}"
    );
    assert!(error.ends_with("`system.elevate`"), "{error}");
}

#[test]
fn a_command_without_a_label_names_the_line_to_add() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Tries again to save.
            SaveAgain,
        }
    });
    assert_eq!(
        error,
        "`note-save-again` is not in i18n/en-US. Add a line such as `note-save-again = Save \
         again` to i18n/en-US/main.ftl."
    );
}

#[test]
fn a_group_without_its_words_has_its_trait_and_one_error_for_each_command() {
    let input = parse_quote! {
        enum NoteCommand {
            /// Tries again to save.
            SaveAgain,
            /// Opens a note.
            #[command(internal)]
            Loaded,
            /// Sends the notes.
            SendAll,
        }
    };
    let derived = super::expand(&input, &Context::for_tests("note-new = New", None)).unwrap();
    let faults: Vec<String> = derived.faults.iter().map(ToString::to_string).collect();
    assert!(faults[0].starts_with("`note-save-again` is not in"), "{faults:?}");
    assert!(faults[1].starts_with("`note-send-all` is not in"), "{faults:?}");
    assert_eq!(faults.len(), 2);
    let told = derived.told().to_string().replace(' ', "");
    assert!(told.contains("impl::dukui::CommandsforNoteCommand"), "{told}");
    assert_eq!(told.matches("compile_error").count(), 2);
}

#[test]
fn a_message_names_only_the_command_s_arguments() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Sets a note's title.
            SetTitle { note: NoteId, #[value] name: String },
        }
    });
    assert_eq!(
        error,
        "`note-set-title` uses `$title`, which `NoteCommand::SetTitle` does not have. Its \
         arguments are `note`, `name`."
    );
}

#[test]
fn a_label_that_uses_arguments_needs_a_title() {
    let english = "note-open = Open { $name }\n";
    let error = expand(
        &parse_quote! {
            enum NoteCommand {
                /// Opens a note.
                Open { name: String },
            }
        },
        &Context::for_tests(english, None),
    );
    assert_eq!(
        error.err().unwrap().to_string(),
        "The label of `note-open` uses the command's arguments, so it needs a `.title`: the \
         command's name where its arguments are not at hand, such as `.title = Open`."
    );
    let titled: syn::DeriveInput = parse_quote! {
        enum NoteCommand {
            /// Opens a recent note.
            OpenRecent { name: String },
        }
    };
    assert!(derive(&titled).is_ok());
}

#[test]
fn a_confirmed_command_needs_its_question() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(confirm)]
            Save,
        }
    });
    assert_eq!(
        error,
        "`note-save` is `confirm`, so its message needs a `.confirm` attribute, the question \
         DukUI asks. Add it in i18n/en-US/main.ftl."
    );
    let asked: syn::DeriveInput = parse_quote! {
        enum NoteCommand {
            /// Empties the trash for good.
            #[command(destructive, confirm)]
            EmptyTrash,
        }
    };
    assert!(derive(&asked).is_ok());
}

#[test]
fn an_internal_command_s_message_names_only_its_undo_step() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            #[command(internal)]
            Loaded(Vec<Note>),
        }
    });
    assert!(
        error.starts_with(
            "`note-loaded` is the message of `NoteCommand::Loaded`, which is internal"
        ),
        "{error}"
    );
    let restore: syn::DeriveInput = parse_quote! {
        enum NoteCommand {
            #[command(internal)]
            Restore(Vec<Note>),
        }
    };
    assert!(derive(&restore).is_ok());
}

#[test]
fn a_command_people_reach_needs_a_doc_comment() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            New,
        }
    });
    assert_eq!(
        error,
        "`NoteCommand::New` has no doc comment, which is its description for clients and \
         developers. Add one that says what it does."
    );
}

#[test]
fn two_commands_cannot_share_a_shortcut_or_an_id() {
    let error = refusal(&parse_quote! {
        enum EditorCommand {
            /// Redoes.
            #[command(shortcut = "Ctrl+Shift+Z")]
            Redo,
            /// Zooms.
            #[command(shortcut = ["F12", "Ctrl+Shift+Z"])]
            Zoom,
        }
    });
    assert_eq!(
        error,
        "Shortcut `Ctrl+Shift+Z` is used by both `EditorCommand::Redo` and `EditorCommand::Zoom`."
    );
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            Save,
            /// Saves too.
            #[command(id = "save")]
            Zoom,
        }
    });
    assert!(
        error.starts_with(
            "`NoteCommand::Zoom` and `NoteCommand::Save` both have the ID `note.save`"
        ),
        "{error}"
    );
}

#[test]
fn only_an_internal_command_has_several_unnamed_fields() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Moves a note.
            Zoom(f64, f64),
        }
    });
    assert!(error.starts_with("`NoteCommand::Zoom` has several unnamed fields"), "{error}");
}

#[test]
fn a_command_sets_at_most_one_value() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Sets a note's title.
            SetTitle { #[value] note: NoteId, #[value] title: String },
        }
    });
    assert_eq!(error, "`NoteCommand::SetTitle` marks two fields `#[value]`; a command sets one");
}

#[test]
fn an_unknown_attribute_lists_those_a_command_takes() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(dangerous)]
            Save,
        }
    });
    assert!(
        error.starts_with("`dangerous` is not a command attribute. A command takes `destructive`"),
        "{error}"
    );
}

#[test]
fn a_struct_is_not_a_command_group() {
    let error = refusal(&parse_quote! {
        struct NoteCommand;
    });
    assert_eq!(error, "`NoteCommand` is not an enum: a command group is an enum of commands");
}

#[test]
fn a_library_s_group_takes_its_name_first() {
    let english = "acme-chat-message-send = Send\n";
    let tokens = expand(
        &parse_quote! {
            enum MessageCommand {
                /// Sends the message.
                Send,
            }
        },
        &Context::for_tests(english, Some("acme-chat")),
    )
    .unwrap()
    .to_string();
    assert!(tokens.contains("\"acme-chat-message.send\""), "{tokens}");
}

#[test]
fn a_bridge_command_cannot_carry_what_only_the_person_gives_however_it_is_held() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(bridge)]
            Save { files: Option<Vec<FileRef>> },
        }
    });
    assert_eq!(
        error,
        "`#[command(bridge)]` cannot go on `NoteCommand::Save`, which carries a `FileRef` that \
         only the person can give. A page may ask only for what a client could."
    );
}

#[test]
fn a_standard_share_cannot_run_while_locked() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Shares.
            #[command(standard = Share, while_locked)]
            Reply,
        }
    });
    assert!(error.starts_with("`Reply` uses `share`, which sends data out of the app"), "{error}");
}

#[test]
fn shortcuts_clash_whatever_order_their_modifiers_are_in_and_with_binds() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(shortcut = "Ctrl+Shift+S")]
            Save,
            /// Replies.
            #[command(shortcut = "shift+ctrl+s")]
            Reply,
        }
    });
    assert_eq!(
        error,
        "Shortcut `shift+ctrl+s` is used by both `NoteCommand::Save` and `NoteCommand::Reply`."
    );
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(shortcut = "Ctrl+1")]
            Save,
            /// Zooms.
            #[command(bind("Ctrl+1", 1.0))]
            Zoom(f64),
        }
    });
    assert_eq!(
        error,
        "Shortcut `Ctrl+1` is used by both `NoteCommand::Save` and `NoteCommand::Zoom`."
    );
}

#[test]
fn a_shortcut_that_does_not_read_is_refused_when_the_app_is_compiled() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(shortcut = "Ctrl+Sve")]
            Save,
        }
    });
    assert_eq!(
        error,
        "Shortcut `Ctrl+Sve` names no key: `Sve` is neither a key's name, such as `Up` or \
         `F5`, nor one character."
    );
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Zooms.
            #[command(bind("Hyper+1", 1.0))]
            Zoom(f64),
        }
    });
    assert!(error.contains("`Hyper`, which is no modifier"), "{error}");
}

#[test]
fn a_shortcut_of_a_character_with_no_case_clashes_with_or_without_shift() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Zooms in.
            #[command(shortcut = "Ctrl++")]
            Zoom,
            /// Saves.
            #[command(shortcut = "Ctrl+Shift++")]
            Save,
        }
    });
    assert_eq!(
        error,
        "Shortcut `Ctrl+Shift++` is used by both `NoteCommand::Zoom` and `NoteCommand::Save`."
    );
    // A letter's Shift is a part of its shortcut.
    derive(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(shortcut = "Ctrl+S")]
            Save,
            /// Replies.
            #[command(shortcut = "Ctrl+Shift+S")]
            Reply,
        }
    })
    .unwrap();
}

#[test]
fn a_sequence_of_two_chords_reads_and_three_are_refused() {
    derive(&parse_quote! {
        enum NoteCommand {
            /// Comments.
            #[command(shortcut = "Ctrl+K Ctrl+C", bind("Ctrl+K Ctrl+0", 0.0))]
            Zoom(f64),
        }
    })
    .unwrap();
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Comments.
            #[command(shortcut = "Ctrl+K Ctrl+C Ctrl+D")]
            Save,
        }
    });
    assert_eq!(
        error,
        "Shortcut `Ctrl+K Ctrl+C Ctrl+D` presses 3 chords one after another; a sequence has two."
    );
}

#[test]
fn a_sequence_clashes_with_an_equal_one_and_with_a_whole_shortcut_of_its_first_chord() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(shortcut = "Ctrl+K Ctrl+C")]
            Save,
            /// Replies.
            #[command(shortcut = "ctrl+k ctrl+c")]
            Reply,
        }
    });
    assert_eq!(
        error,
        "Shortcut `ctrl+k ctrl+c` is used by both `NoteCommand::Save` and `NoteCommand::Reply`."
    );
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(shortcut = "Ctrl+K")]
            Save,
            /// Replies.
            #[command(shortcut = "Ctrl+K Ctrl+C")]
            Reply,
        }
    });
    assert!(
        error.starts_with("Shortcut `Ctrl+K Ctrl+C` of `NoteCommand::Reply` begins with `Ctrl+K`")
    );
    assert!(error.contains("whole shortcut of `NoteCommand::Save`"), "{error}");
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Replies.
            #[command(shortcut = "Ctrl+K Ctrl+C")]
            Reply,
            /// Saves.
            #[command(shortcut = "Ctrl+K")]
            Save,
        }
    });
    assert!(error.contains("first chord of a sequence of `NoteCommand::Reply`"), "{error}");
    // Two sequences may share a first chord.
    derive(&parse_quote! {
        enum NoteCommand {
            /// Comments.
            #[command(shortcut = "Ctrl+K Ctrl+C")]
            Comment,
            /// Uncomments.
            #[command(shortcut = "Ctrl+K Ctrl+U")]
            Uncomment,
        }
    })
    .unwrap();
}

#[test]
fn a_global_shortcut_is_one_chord_with_a_modifier_that_the_system_does_not_take_for_every_app() {
    let refused = |written: &str| {
        refusal(&parse_quote! {
            #[commands(model = Library)]
            enum NoteCommand {
                /// Records.
                #[command(global_shortcut = #written)]
                Record,
            }
        })
    };
    let error = refused("F9");
    assert!(error.contains("holds none of Ctrl, Alt or Super"), "{error}");
    assert!(error.contains("taken from every app"), "{error}");
    assert!(refused("Shift+F9").contains("holds none of Ctrl, Alt or Super"));
    assert!(refused("Ctrl+Alt+K Ctrl+C").contains("is a sequence of two chords"));
    assert!(refused("Ctrl+Alt+Foo").contains("names no key"));
    for written in ["Ctrl+Alt+Space", "Super+R", "Alt+F9"] {
        derive(&parse_quote! {
            #[commands(model = Library)]
            enum NoteCommand {
                /// Records.
                #[command(global_shortcut = #written)]
                Record,
            }
        })
        .unwrap();
    }
}

#[test]
fn a_gamepad_button_is_one_of_the_standard_layout_that_no_window_keeps() {
    let refused = |written: &str| {
        refusal(&parse_quote! {
            enum NoteCommand {
                /// Saves.
                #[command(gamepad = #written)]
                Save,
            }
        })
    };
    assert!(refused("Cross").contains("`Cross`, which is no button of the standard layout"));
    assert!(refused("South").contains("does the same in every app"));
    assert!(refused("DpadUp").contains("does the same in every app"));
    assert!(refused("LeftShoulder").contains("a shoulder or a trigger alone"));
    assert!(refused("South+West").contains("only a shoulder or a trigger can be held"));
    assert!(refused("North+West").contains("only a shoulder or a trigger can be held"));
    assert!(refused("LeftShoulder+South").contains("does the same in every app"));
    assert!(refused("LeftShoulder+West+North").contains("more than two buttons"));
    for written in ["North", "LeftShoulder+West", "RightTrigger+RightStick", "Misc", "Touchpad"] {
        let accepted: syn::DeriveInput = parse_quote! {
            enum NoteCommand {
                /// Saves.
                #[command(gamepad = #written)]
                Save,
            }
        };
        assert!(derive(&accepted).is_ok(), "{written}");
    }
}

#[test]
fn two_commands_cannot_share_a_gamepad_button() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(gamepad = ["North", "West"])]
            Save,
            /// Replies.
            #[command(gamepad = "LeftShoulder+West")]
            Reply,
            /// Zooms.
            #[command(gamepad = "North")]
            Zoom,
        }
    });
    assert_eq!(
        error,
        "Gamepad binding `North` is used by both `NoteCommand::Save` and `NoteCommand::Zoom`."
    );
}

#[test]
fn the_generated_attributes_carry_the_global_shortcut_and_the_buttons() {
    let tokens = derive(&parse_quote! {
        #[commands(model = Library)]
        enum NoteCommand {
            /// Records.
            #[command(global_shortcut = "Ctrl+Alt+R", gamepad = ["North", "LeftShoulder+West"])]
            Record,
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    for expected in
        [r#".global_shortcut("Ctrl+Alt+R")"#, r#".gamepad(&["North","LeftShoulder+West"])"#]
    {
        assert!(tokens.contains(expected), "no `{expected}` in {tokens}");
    }
}

#[test]
fn keyed_is_written_for_the_commands_a_key_reaches_and_for_no_other() {
    let tokens = derive(&parse_quote! {
        enum NoteCommand {
            /// Saves.
            #[command(shortcut = "Ctrl+S")]
            Save,
            /// Deletes.
            #[command(standard = Delete)]
            Remove,
            /// Zooms.
            #[command(bind("Ctrl+0", 1.0))]
            Zoom(f64),
            /// Sorts, for a note.
            #[command(bind("Ctrl+1", Order::Newest))]
            Sort { note: u64, #[value] order: Order },
            /// Opens.
            Open(u64),
            /// Restores.
            #[command(internal)]
            Restore(Vec<u8>),
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    for expected in [
        r#"keys:&["Ctrl+S"],make:::dukui::__private::KeyedMake::Whole(NoteCommand::Save)"#,
        r"keys:&[],make:::dukui::__private::KeyedMake::Whole(NoteCommand::Remove)",
        r#"keys:&["Ctrl+0"],make:::dukui::__private::KeyedMake::Whole(NoteCommand::Zoom(1.0))"#,
        r#"::dukui::__private::KeyedMake::Rebind{id:"note.sort",rebind:|command:NoteCommand|"#,
        "letvalue:Order=Order::Newest;::dukui::SetsValue::with_value(command,value)",
    ] {
        assert!(tokens.contains(expected), "no `{expected}` in {tokens}");
    }
    assert_eq!(tokens.matches("::dukui::__private::Keyed{").count(), 4, "{tokens}");
}

#[test]
fn a_group_with_nothing_a_key_reaches_writes_no_keyed() {
    let tokens = derive(&parse_quote! {
        enum NoteCommand {
            /// Opens.
            Open(u64),
        }
    })
    .unwrap()
    .to_string();
    assert!(!tokens.contains("fn keyed"), "{tokens}");
}

#[test]
fn a_name_that_is_not_ascii_needs_an_id() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Sets the size.
            Größe(u32),
        }
    });
    assert!(
        error.starts_with("`Größe` makes the ID `größe`, which is not lowercase ASCII"),
        "{error}"
    );
}

#[test]
fn only_a_list_argument_is_counted() {
    let input: syn::DeriveInput = parse_quote! {
        enum NoteCommand {
            /// Deletes notes.
            Delete { notes: Keys<NoteId> },
        }
    };
    assert!(derive(&input).is_ok());
    let english = "note-delete = Delete\n    .card = Delete { $notes-count } notes\n";
    let input: syn::DeriveInput = parse_quote! {
        enum NoteCommand {
            /// Deletes a note.
            Delete { notes: String },
        }
    };
    let error = expand(&input, &Context::for_tests(english, None)).unwrap_err().to_string();
    assert!(error.contains("`$notes-count`"), "{error}");
}

#[test]
fn choices_need_an_owner_whose_query_lists_them() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Opens a recent note.
            OpenRecent { #[arg(choices = recent)] name: String },
        }
    });
    assert!(error.starts_with("`choices = recent` names a query of the group's owner"), "{error}");
    let tokens = derive(&parse_quote! {
        #[commands(model = Library)]
        enum NoteCommand {
            /// Opens a recent note.
            OpenRecent { #[arg(choices = recent)] name: String },
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    assert!(tokens.contains("<Library>::RECENT.name().to_owned()"), "{tokens}");
}

#[test]
fn uses_takes_the_constants_and_names_them_for_the_compiler() {
    let tokens = derive(&parse_quote! {
        enum NoteCommand {
            /// Replies.
            #[command(uses(dukui::command::uses::MAIL_SEND))]
            Reply,
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    assert!(tokens.contains("let_:&str=dukui::command::uses::MAIL_SEND;"), "{tokens}");
    assert!(tokens.contains(".uses(&[\"mail.send\"])"), "{tokens}");
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Replies.
            #[command(uses(uses::TELEPORT))]
            Reply,
        }
    });
    assert!(error.starts_with("this is not one of `dukui::command::uses`' constants"), "{error}");
}

#[test]
fn the_generated_code_names_nothing_an_app_could_shadow() {
    let tokens = derive(&parse_quote! {
        enum NoteCommand {
            /// Zooms.
            Zoom(f64),
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    assert!(
        tokens.contains("impl<__DukuiValue:'static>::dukui::SetsValue<__DukuiValue>"),
        "{tokens}"
    );
    assert!(!tokens.contains("=>Some(") && !tokens.contains("(None"), "{tokens}");
    let empty = derive(&parse_quote! { enum NoteCommand {} }).unwrap().to_string().replace(' ', "");
    assert_eq!(empty.matches("match*self{}").count(), 5, "{empty}");
}

#[test]
fn a_command_carries_its_message_with_the_english_entry_and_its_arguments() {
    let english = "note-open-recent = Open { $name }\n    .title = Open Recent\nnote-new = New\n";
    let tokens = expand(
        &parse_quote! {
            enum NoteCommand {
                /// Opens a note.
                OpenRecent { name: String },
                /// Makes a note.
                New,
                /// Only the app sends it.
                #[command(internal)]
                Loaded,
            }
        },
        &Context::for_tests(english, None),
    )
    .unwrap()
    .to_string();
    assert!(tokens.contains("fn message (& self)"), "{tokens}");
    assert!(
        tokens.contains(
            ":: dukui :: Text :: message_in (\"note-open-recent\" , \"note-open-recent = Open { $name }\\n    .title = Open Recent\\n\")"
        ),
        "{tokens}"
    );
    assert!(tokens.contains(":: dukui :: __private :: Probe (field_name)"), "{tokens}");
    assert!(
        tokens.contains("_ => :: core :: option :: Option :: None"),
        "a command with no message answers none: {tokens}"
    );
}

#[test]
fn a_value_says_its_choice_unless_the_label_already_does() {
    let tokens = derive(&parse_quote! {
        #[commands(prefix = "note", model = Library)]
        enum NoteCommand {
            /// Sorts the list.
            Sort(NoteOrder),
            /// Opens a note opened before.
            OpenRecent { name: String },
        }
    })
    .unwrap()
    .to_string()
    .replace(' ', "");
    assert!(tokens.contains("fnchoice(&self)"), "{tokens}");
    assert_eq!(tokens.matches("{Chosenas_,Unchosenas_}").count(), 1, "{tokens}");
}

#[test]
fn a_command_that_carries_a_secret_has_a_label_and_no_form_outside_the_app() {
    let tokens = derive(&parse_quote! {
        enum NoteCommand {
            /// Locks the note with what is typed.
            Lock { note: String, #[value] passphrase: Secret },
            /// Opens a note.
            Open(String),
        }
    })
    .unwrap()
    .to_string();
    assert!(tokens.contains("Attributes :: new () . not_scriptable () . secret ()"), "{tokens}");
    assert!(
        tokens.contains("\"note.lock\" => :: dukui :: __private :: typed_by_the_person ()"),
        "{tokens}"
    );
    // Neither written as an argument nor read as one.
    assert!(!tokens.contains("In < Secret >"), "{tokens}");
    assert!(!tokens.contains("command_arg :: < Secret >"), "{tokens}");
}

#[test]
fn a_secret_is_a_field_of_its_own() {
    for ty in ["Option<Secret>", "Vec<dukui::Secret>", "(Secret, u8)"] {
        let ty: syn::Type = syn::parse_str(ty).unwrap();
        let error = refusal(&parse_quote! {
            enum NoteCommand {
                /// Locks the note with what is typed.
                Lock { note: String, passphrase: #ty },
            }
        });
        assert!(error.starts_with("`NoteCommand::Lock` holds a `Secret` inside"), "{error}");
    }
}

#[test]
fn nothing_but_the_person_sends_a_secret() {
    let attributes: [syn::Attribute; 4] = [
        parse_quote!(#[command(always_ask)]),
        parse_quote!(#[command(bridge)]),
        parse_quote!(#[command(while_locked)]),
        parse_quote!(#[command(bind("Ctrl+1", Secret::new("hunter2")))]),
    ];
    for (name, attribute) in ["always_ask", "bridge", "while_locked", "bind"].iter().zip(attributes)
    {
        let error = refusal(&parse_quote! {
            enum NoteCommand {
                /// Opens with what is typed.
                #attribute
                Open(Secret),
            }
        });
        assert!(error.starts_with("`NoteCommand::Open` carries a `Secret`"), "{error}");
        assert!(error.contains(&format!("Remove `{name}`")), "{error}");
    }
    let error = refusal(&parse_quote! {
        #[commands(component = Notes)]
        enum NoteCommand {
            /// Opens with what is typed.
            Open(#[arg(choices = passwords)] Secret),
        }
    });
    assert!(error.contains("would list the secrets"), "{error}");
}

#[test]
fn no_text_shows_a_secret() {
    let error = refusal(&parse_quote! {
        enum NoteCommand {
            /// Tells what is typed.
            Tell(Secret),
        }
    });
    assert_eq!(
        error,
        "`note-tell` uses `$value`, which is a `Secret` of `NoteCommand::Tell`: no text shows one"
    );
}
