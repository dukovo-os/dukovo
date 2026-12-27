// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The languages whose texts are colored: how each writes its remarks and
//! its texts, and which words are its own.

/// How a language is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// As code: words, numbers, texts and remarks, by the rest of the row.
    Code,
    /// As tags with attributes: HTML and XML.
    Tags,
    /// As a style sheet: code whose names have dashes, and a name before a
    /// colon is one of a value.
    Styles,
    /// As values in brackets, some with names: JSON.
    Values,
    /// As lines of a name and its value: INI, TOML, YAML.
    Pairs,
    /// As a list of changes.
    Changes,
    /// As Markdown.
    Markdown,
}

/// Something between two marks: a text or a remark.
#[derive(Clone, Copy, Debug)]
pub struct Between {
    /// What it begins with.
    pub start: &'static str,
    /// What it ends with.
    pub end: &'static str,
    /// Whether a backslash takes its meaning from the mark after it.
    pub escapes: bool,
    /// Whether it may go over the end of a line.
    pub lines: bool,
}

/// A language.
#[derive(Clone, Copy, Debug)]
pub struct Language {
    /// The endings of its files, in small letters.
    pub endings: &'static [&'static str],
    /// Whole names of files, in small letters.
    pub names: &'static [&'static str],
    /// The programs that run it, as a first line `#!/usr/bin/env NAME` says.
    pub run_by: &'static [&'static str],
    /// How it is read.
    pub way: Way,
    /// What begins a remark that ends with its line.
    pub remarks: &'static [&'static str],
    /// Its remarks between two marks.
    pub long_remarks: &'static [Between],
    /// Its texts.
    pub texts: &'static [Between],
    /// Its own words, between spaces.
    pub words: &'static str,
    /// Names of types that are its own.
    pub types: &'static str,
    /// Words that stand for a value.
    pub values: &'static str,
    /// Functions and commands that come with it.
    pub functions: &'static str,
    /// Whether SELECT is select.
    pub any_case: bool,
    /// Whether a name that begins with a capital is a type.
    pub capitals: bool,
    /// Whether a name before a bracket is something that is called.
    pub calls: bool,
    /// Whether `functions` are commands, which stand where one begins.
    pub commands: bool,
    /// Marks that make the name after them one of a value: `$`.
    pub sigils: &'static str,
    /// Marks that make the name after them something for the tool: `@`, and
    /// at the start of a line `#` and `.`.
    pub directives: &'static str,
}

const NONE: Language = Language {
    endings: &[],
    names: &[],
    run_by: &[],
    way: Way::Code,
    remarks: &[],
    long_remarks: &[],
    texts: &[],
    words: "",
    types: "",
    values: "",
    functions: "",
    any_case: false,
    capitals: false,
    calls: false,
    commands: false,
    sigils: "",
    directives: "",
};

const fn text(mark: &'static str) -> Between {
    Between { start: mark, end: mark, escapes: true, lines: false }
}

const fn long(start: &'static str, end: &'static str) -> Between {
    Between { start, end, escapes: false, lines: true }
}

const fn long_text(mark: &'static str) -> Between {
    Between { start: mark, end: mark, escapes: true, lines: true }
}

const SLASHES: &[&str] = &["//"];
const HASH: &[&str] = &["#"];
const STARS: &[Between] = &[long("/*", "*/")];
const QUOTES: &[Between] = &[text("\""), text("'")];

/// What languages like C share.
const LIKE_C: Language = Language {
    remarks: SLASHES,
    long_remarks: STARS,
    texts: QUOTES,
    values: "true false null",
    calls: true,
    ..NONE
};

/// Every language. A file goes to the first that knows it.
pub static LANGUAGES: &[Language] = &[
    Language {
        endings: &["rs"],
        texts: &[long("r#\"", "\"#"), long("r\"", "\""), long_text("\"")],
        words: "as async await break const continue crate dyn else enum extern fn for if impl in \
                let loop match mod move mut pub ref return self static struct super trait type \
                union unsafe use where while",
        types: "bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize Self",
        values: "true false None Some Ok Err",
        capitals: true,
        directives: "#",
        ..LIKE_C
    },
    Language {
        endings: &[
            "c", "h", "cc", "cpp", "cxx", "hh", "hpp", "hxx", "m", "mm", "ino", "glsl", "vert",
            "frag",
        ],
        texts: &[long("R\"(", ")\""), text("\""), text("'")],
        words: "alignas alignof asm auto break case catch class const consteval constexpr \
                constinit const_cast continue co_await co_return co_yield decltype default delete \
                do dynamic_cast else enum explicit export extern final for friend goto if inline \
                mutable namespace new noexcept operator override private protected public register \
                reinterpret_cast restrict return sizeof static static_assert static_cast struct \
                switch template this thread_local throw try typedef typeid typename union using \
                virtual volatile while",
        types: "bool char char8_t char16_t char32_t double float int long short signed unsigned \
                void wchar_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t \
                size_t ssize_t ptrdiff_t intptr_t uintptr_t FILE",
        values: "true false nullptr NULL",
        directives: "#",
        ..LIKE_C
    },
    Language {
        endings: &["cs"],
        texts: &[long("@\"", "\""), text("\""), text("'")],
        words: "abstract as async await base break case catch checked class const continue \
                default delegate do else enum event explicit extern finally fixed for foreach get \
                goto if implicit in init interface internal is lock namespace new operator out \
                override params partial private protected public readonly record ref return sealed \
                set sizeof static struct switch this throw try typeof unchecked unsafe using value \
                var virtual when where while yield",
        types: "bool byte char decimal double dynamic float int long object sbyte short string \
                uint ulong ushort void",
        capitals: true,
        directives: "#",
        ..LIKE_C
    },
    Language {
        endings: &["java", "gradle", "groovy"],
        texts: &[long_text("\"\"\""), text("\""), text("'")],
        words: "abstract assert break case catch class const continue default def do else enum \
                extends final finally for goto if implements import instanceof interface native new \
                package private protected public record return sealed static strictfp super switch \
                synchronized this throw throws transient try var volatile while yield",
        types: "boolean byte char double float int long short void",
        capitals: true,
        directives: "@",
        ..LIKE_C
    },
    Language {
        endings: &["kt", "kts"],
        texts: &[long_text("\"\"\""), text("\""), text("'")],
        words: "abstract actual annotation as break by catch class companion const constructor \
                continue crossinline data do else enum expect external final finally for fun get if \
                import in infix init inline inner interface internal is lateinit noinline object \
                open operator out override package private protected public reified return sealed \
                set super suspend tailrec this throw try typealias val var vararg when where while",
        capitals: true,
        directives: "@",
        ..LIKE_C
    },
    Language {
        endings: &["swift"],
        run_by: &["swift"],
        texts: &[long_text("\"\"\""), text("\"")],
        words: "actor any as associatedtype async await break case catch class continue convenience \
                default defer deinit do else enum extension fallthrough fileprivate final for func \
                get guard if import in indirect init inout internal is isolated lazy let mutating \
                nonisolated open operator override private protocol public repeat required rethrows \
                return self set some static struct subscript super switch throw throws try typealias \
                unowned var weak where while",
        values: "true false nil",
        capitals: true,
        directives: "@#",
        ..LIKE_C
    },
    Language {
        endings: &["go"],
        texts: &[long("`", "`"), text("\""), text("'")],
        words: "break case chan const continue default defer else fallthrough for func go goto if \
                import interface map package range return select struct switch type var",
        types: "any bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 \
                rune string uint uint8 uint16 uint32 uint64 uintptr",
        values: "true false nil iota",
        ..LIKE_C
    },
    Language {
        endings: &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "qml"],
        run_by: &["node", "deno", "bun"],
        texts: &[long_text("`"), text("\""), text("'")],
        words: "abstract as async await break case catch class const continue debugger declare \
                default delete do else enum export extends finally for from function get if \
                implements import in instanceof interface is keyof let namespace new of private \
                protected public readonly return satisfies set static super switch this throw try \
                type typeof var void while with yield",
        types: "any bigint boolean never number object string symbol unknown",
        values: "true false null undefined NaN Infinity",
        capitals: true,
        directives: "@",
        ..LIKE_C
    },
    Language {
        endings: &["py", "pyi", "pyw", "bzl", "star"],
        names: &["sconstruct", "wscript"],
        run_by: &["python", "python3"],
        remarks: HASH,
        texts: &[long_text("\"\"\""), long_text("'''"), text("\""), text("'")],
        words: "and as assert async await break case class continue def del elif else except finally \
                for from global if import in is lambda match nonlocal not or pass raise return try \
                type while with yield",
        types: "bool bytes dict float frozenset int list object set str tuple",
        values: "True False None Ellipsis self cls",
        functions: "abs all any enumerate filter getattr hasattr input isinstance iter len map max \
                    min next open print range repr reversed round sorted sum super zip",
        capitals: true,
        calls: true,
        directives: "@",
        ..NONE
    },
    Language {
        endings: &["rb", "rake", "gemspec"],
        names: &["rakefile", "gemfile", "vagrantfile"],
        run_by: &["ruby"],
        remarks: HASH,
        long_remarks: &[long("=begin", "=end")],
        texts: QUOTES,
        words: "alias and begin break case class def defined do else elsif end ensure for if in \
                module next not or redo rescue retry return self super then undef unless until when \
                while yield",
        values: "true false nil",
        functions: "attr_accessor attr_reader attr_writer include extend lambda loop p proc puts \
                    raise require require_relative",
        capitals: true,
        calls: true,
        sigils: "@$",
        ..NONE
    },
    Language {
        endings: &["php", "phtml"],
        run_by: &["php"],
        remarks: &["//", "#"],
        words: "abstract and as break case catch class clone const continue declare default do echo \
                else elseif enum extends final finally fn for foreach function global goto if \
                implements include include_once instanceof insteadof interface isset list match \
                namespace new or print private protected public readonly require require_once return \
                static switch throw trait try unset use var while xor yield",
        types: "array bool callable float int iterable mixed never object string void",
        any_case: true,
        sigils: "$",
        ..LIKE_C
    },
    Language {
        endings: &["pl", "pm", "t"],
        run_by: &["perl"],
        remarks: HASH,
        long_remarks: &[long("=pod", "=cut"), long("=head1", "=cut")],
        texts: QUOTES,
        words: "and cmp continue do else elsif eq for foreach ge given gt if last le lt my ne next \
                no not or our package redo require return sub unless until use when while xor",
        functions: "chomp close defined delete die each exists grep join keys length map open pop \
                    print printf push ref say scalar shift sort split sprintf substr unshift values \
                    warn",
        calls: true,
        sigils: "$@%",
        ..NONE
    },
    Language {
        endings: &["lua"],
        run_by: &["lua"],
        remarks: &["--"],
        long_remarks: &[long("--[[", "]]")],
        texts: &[long("[[", "]]"), text("\""), text("'")],
        words: "and break do else elseif end for function goto if in local not or repeat return then \
                until while",
        values: "true false nil",
        functions: "assert error ipairs next pairs pcall print require select setmetatable tonumber \
                    tostring type",
        calls: true,
        ..NONE
    },
    Language {
        endings: &["sh", "bash", "zsh", "fish", "ksh", "nk", "nukesh"],
        names: &[
            ".bashrc",
            ".profile",
            ".bash_profile",
            ".zshrc",
            ".nukeshrc",
            "pkgbuild",
            "apkbuild",
        ],
        run_by: &["sh", "bash", "dash", "zsh", "ksh", "fish", "nukesh"],
        remarks: HASH,
        texts: &[long_text("\""), long("'", "'")],
        words: "break case continue do done elif else esac fi for function if in select then until \
                while",
        functions: "alias awk bg cat cd chmod chown command cp curl cut date dirname basename echo \
                    env eval exec exit export false fg find git grep head kill let ln local ls \
                    mkdir mktemp mv printf pwd read readonly return rm rmdir sed set shift sleep \
                    sort source sudo tail tar tee test touch tr trap true umask uniq unset wait wc \
                    xargs",
        commands: true,
        sigils: "$",
        ..NONE
    },
    Language {
        endings: &["ps1", "psm1", "psd1"],
        run_by: &["pwsh"],
        remarks: HASH,
        long_remarks: &[long("<#", "#>")],
        texts: &[long("@\"", "\"@"), text("\""), text("'")],
        words: "begin break catch class continue data do dynamicparam else elseif end enum exit \
                filter finally for foreach function if in param process return switch throw trap try \
                until using while",
        any_case: true,
        calls: true,
        sigils: "$",
        ..NONE
    },
    Language {
        endings: &["bat", "cmd"],
        remarks: &["rem ", "REM ", "::"],
        texts: &[text("\"")],
        words: "call defined do else errorlevel exist exit for goto if in not",
        functions: "cd copy del dir echo md mkdir move pause popd pushd rd ren rmdir set setlocal \
                    start title type",
        commands: true,
        any_case: true,
        sigils: "%",
        ..NONE
    },
    Language {
        endings: &["sql"],
        remarks: &["--"],
        long_remarks: STARS,
        texts: QUOTES,
        words: "add all alter and as asc begin between by cascade case check column commit \
                constraint create cross database default delete desc distinct drop else end except \
                exists explain foreign from full function grant group having if in index inner insert \
                intersect into is join key left like limit natural not null offset on or order outer \
                over partition pragma primary procedure references returning revoke right rollback \
                row rows select set table temporary then to transaction trigger union unique update \
                using values view virtual when where with",
        types: "bigint binary blob boolean bytea char date decimal double float int integer interval \
                json jsonb numeric real serial smallint text time timestamp timestamptz uuid varchar",
        any_case: true,
        calls: true,
        ..NONE
    },
    Language {
        endings: &["css", "scss", "sass", "less"],
        way: Way::Styles,
        remarks: SLASHES,
        long_remarks: STARS,
        texts: QUOTES,
        words: "important from to and not only",
        calls: true,
        sigils: "$",
        directives: "@",
        ..NONE
    },
    Language {
        endings: &["r"],
        run_by: &["Rscript"],
        remarks: HASH,
        texts: QUOTES,
        words: "break else for function if in next repeat return while library",
        values: "TRUE FALSE NULL NA Inf NaN",
        calls: true,
        ..NONE
    },
    Language {
        endings: &["hs", "lhs", "elm", "purs"],
        remarks: &["--"],
        long_remarks: &[long("{-", "-}")],
        texts: &[text("\"")],
        words: "case class data default deriving do else family forall foreign hiding if import in \
                infix infixl infixr instance let module newtype of port qualified then type where",
        capitals: true,
        ..NONE
    },
    Language {
        endings: &["ml", "mli", "fs", "fsi", "fsx"],
        remarks: SLASHES,
        long_remarks: &[long("(*", "*)")],
        texts: &[text("\"")],
        words: "and as assert begin class constraint do done downto else end exception external for \
                fun function functor if in include inherit initializer lazy let match member method \
                module mutable namespace new object of open or override private rec sig static \
                struct then to try type use val virtual when while with yield",
        types: "bool char exn float int list option string unit",
        values: "true false",
        capitals: true,
        ..NONE
    },
    Language {
        endings: &["zig"],
        remarks: SLASHES,
        texts: QUOTES,
        words: "addrspace align allowzero and anyframe anytype asm async await break catch comptime \
                const continue defer else enum errdefer error export extern fn for if inline noalias \
                nosuspend opaque or orelse packed pub resume return struct suspend switch test \
                threadlocal try union unreachable usingnamespace var volatile while",
        types: "bool f16 f32 f64 f128 i8 i16 i32 i64 i128 isize type u8 u16 u32 u64 u128 usize void",
        values: "true false null undefined",
        calls: true,
        directives: "@",
        ..NONE
    },
    Language {
        endings: &["dart"],
        texts: &[long_text("'''"), long_text("\"\"\""), text("\""), text("'")],
        words: "abstract as assert async await base break case catch class const continue covariant \
                default deferred do else enum export extends extension external factory final \
                finally for get hide if implements import in interface is late library mixin new on \
                operator part required rethrow return sealed set show static super switch sync this \
                throw try typedef var when while with yield",
        types: "bool double dynamic int num void",
        capitals: true,
        directives: "@",
        ..LIKE_C
    },
    Language {
        endings: &["scala", "sc"],
        texts: &[long_text("\"\"\""), text("\""), text("'")],
        words: "abstract case catch class def do else enum export extends extension final finally \
                for given if implicit import lazy match new object override package private protected \
                return sealed super then this throw trait try type using val var while with yield",
        capitals: true,
        directives: "@",
        ..LIKE_C
    },
    Language {
        endings: &["ex", "exs"],
        run_by: &["elixir"],
        remarks: HASH,
        texts: &[long_text("\"\"\""), text("\""), text("'")],
        words: "after alias and case catch cond def defimpl defmacro defmodule defp defprotocol \
                defstruct do else end fn for if import in not or quote raise receive require rescue \
                try unless unquote use when with",
        values: "true false nil",
        capitals: true,
        calls: true,
        directives: "@",
        ..NONE
    },
    Language {
        endings: &["nix"],
        remarks: HASH,
        long_remarks: STARS,
        texts: &[long("''", "''"), long_text("\"")],
        words: "assert else if in inherit let or rec then with",
        values: "true false null",
        functions: "builtins import map throw toString",
        ..NONE
    },
    Language { endings: &["tex", "sty", "cls", "bib"], remarks: &["%"], directives: "\\", ..NONE },
    Language {
        endings: &["s", "asm", "nasm"],
        remarks: &[";", "#", "//"],
        long_remarks: STARS,
        texts: QUOTES,
        sigils: "%$",
        directives: ".",
        ..NONE
    },
    Language {
        endings: &["mk", "mak"],
        names: &["makefile", "gnumakefile", "justfile"],
        remarks: HASH,
        texts: QUOTES,
        words: "define else endef endif export ifdef ifeq ifndef ifneq include override private \
                undefine unexport vpath",
        sigils: "$",
        ..NONE
    },
    Language {
        endings: &["cmake"],
        names: &["cmakelists.txt", "meson.build", "build", "build.bazel", "workspace"],
        remarks: HASH,
        long_remarks: &[long("#[[", "]]")],
        texts: &[long_text("\""), text("'")],
        words: "and break continue else elseif endforeach endfunction endif endmacro endwhile \
                foreach function if in macro not or return while",
        values: "ON OFF TRUE FALSE true false",
        any_case: true,
        calls: true,
        sigils: "$",
        ..NONE
    },
    Language {
        endings: &["dockerfile", "containerfile"],
        names: &["dockerfile", "containerfile"],
        remarks: HASH,
        texts: QUOTES,
        words: "ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL ONBUILD RUN SHELL \
                STOPSIGNAL USER VOLUME WORKDIR",
        sigils: "$",
        ..NONE
    },
    Language { endings: &["diff", "patch"], way: Way::Changes, ..NONE },
    Language {
        endings: &["md", "markdown", "mdown"],
        names: &["readme"],
        way: Way::Markdown,
        ..NONE
    },
    Language {
        endings: &[
            "html", "htm", "xhtml", "xml", "svg", "xsd", "xsl", "xslt", "rss", "atom", "plist",
            "ui", "vue", "svelte", "csproj", "vcxproj", "gpx", "kml", "opf", "ncx",
        ],
        way: Way::Tags,
        long_remarks: &[long("<!--", "-->")],
        texts: &[long("\"", "\""), long("'", "'")],
        ..NONE
    },
    Language {
        endings: &["json", "jsonc", "json5", "geojson", "webmanifest", "ipynb"],
        way: Way::Values,
        texts: &[text("\""), text("'")],
        remarks: SLASHES,
        long_remarks: STARS,
        values: "true false null",
        ..NONE
    },
    Language {
        endings: &[
            "yaml",
            "yml",
            "toml",
            "ini",
            "conf",
            "cfg",
            "desktop",
            "service",
            "socket",
            "timer",
            "properties",
            "env",
            "editorconfig",
            "gitconfig",
            "lock",
        ],
        names: &[".gitconfig", ".editorconfig", ".env"],
        way: Way::Pairs,
        texts: &[long_text("\"\"\""), text("\""), text("'")],
        remarks: &["#", ";"],
        values: "true false null yes no on off",
        ..NONE
    },
];

/// The language that files with this ending are in.
pub fn with(ending: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|language| language.endings.contains(&ending))
}

/// The language of a file called `name` whose text begins with `text`.
pub fn of(name: &str, text: &str) -> Option<&'static Language> {
    let name = name.to_lowercase();
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let by_name = LANGUAGES.iter().find(|language| language.names.contains(&name.as_str()));
    by_name.or_else(|| with(ending)).or_else(|| by_first_line(text))
}

/// By the program that a script's first line names.
fn by_first_line(text: &str) -> Option<&'static Language> {
    if text.starts_with("<?xml") || text.starts_with("<!DOCTYPE html") {
        return LANGUAGES.iter().find(|language| language.way == Way::Tags);
    }
    let line = text.lines().next()?.strip_prefix("#!")?;
    let mut words = line.split_whitespace().map(|word| word.rsplit('/').next().unwrap_or(word));
    let program = words.find(|word| *word != "env" && !word.starts_with('-'))?;
    // "python3.13" is run by python3.
    let program = program.split_once('.').map_or(program, |(program, _)| program);
    LANGUAGES.iter().find(|language| language.run_by.contains(&program))
}
