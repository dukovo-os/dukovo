// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Checks tree-sitter on Radix with its JSON grammar, the way an editor
// uses it: a whole parse, one that reads the text piece by piece, one
// that goes on from the tree before an edit, a text with a mistake in it,
// and a query. Prints "tree-sitter: every check passed" and exits with 0,
// or exits with how many checks failed (/system/tests/tree-sitter/run in
// the posix boot test, radix-posix(7)).

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <tree_sitter/api.h>

#include "tree-sitter-json.h"

static int failures;

#define CHECK(condition) \
	do { \
		if(!(condition)) { \
			printf("tree-sitter: FAILED: %s:%d: %s\n", __FILE__, __LINE__, #condition); \
			failures++; \
		} \
	} while(0)

// The syntax tree of TEXT, below.
#define TEXT "{\"name\": \"caf\u00e9 \u2615\", \"sizes\": [1, -2.5e3, null]}"
#define TREE \
	"(document (object " \
	"(pair key: (string (string_content)) value: (string (string_content))) " \
	"(pair key: (string (string_content)) value: (array (number) (number) (null)))))"

// Whether `tree` prints as `expected`.
static bool prints_as(const TSTree *tree, const char *expected) {
	char *printed = ts_node_string(ts_tree_root_node(tree));
	bool same = !strcmp(printed, expected);
	if(!same)
		printf("tree-sitter: expected %s\ntree-sitter: got      %s\n", expected, printed);
	free(printed);
	return same;
}

static TSTree *parse(TSParser *parser, const TSTree *before, const char *text) {
	return ts_parser_parse_string(parser, before, text, (uint32_t)strlen(text));
}

static void whole(TSParser *parser) {
	TSTree *tree = parse(parser, NULL, TEXT);
	CHECK(prints_as(tree, TREE));
	CHECK(ts_node_end_byte(ts_tree_root_node(tree)) == strlen(TEXT));
	ts_tree_delete(tree);
}

// Gives the text at most three bytes at a time, so that its two and three
// byte characters fall across pieces.
static const char *piece(void *text, uint32_t byte, TSPoint position, uint32_t *length) {
	(void)position;
	size_t left = strlen(text) - byte;
	*length = left < 3 ? (uint32_t)left : 3;
	return (const char *)text + byte;
}

static void pieces(TSParser *parser) {
	char text[] = TEXT;
	TSInput input = {.payload = text, .read = piece, .encoding = TSInputEncodingUTF8};
	TSTree *tree = ts_parser_parse(parser, NULL, input);
	CHECK(prints_as(tree, TREE));
	ts_tree_delete(tree);
}

// Replaces the 1 of [1, 2] with "one", then parses on from the old tree.
static void edited(TSParser *parser) {
	TSTree *before = parse(parser, NULL, "[1, 2]");
	CHECK(prints_as(before, "(document (array (number) (number)))"));
	ts_tree_edit(before, &(TSInputEdit){.start_byte = 1,
								 .old_end_byte = 2,
								 .new_end_byte = 6,
								 .start_point = {0, 1},
								 .old_end_point = {0, 2},
								 .new_end_point = {0, 6}});
	TSTree *after = parse(parser, before, "[\"one\", 2]");
	CHECK(prints_as(after, "(document (array (string (string_content)) (number)))"));
	uint32_t count;
	TSRange *changed = ts_tree_get_changed_ranges(before, after, &count);
	CHECK(count == 1 && changed[0].start_byte == 1 && changed[0].end_byte == 6);
	free(changed);
	ts_tree_delete(before);
	ts_tree_delete(after);
}

// A text cut short still gives a tree, with what is missing marked in it.
static void broken(TSParser *parser) {
	TSTree *tree = parse(parser, NULL, "[1, 2");
	CHECK(ts_node_has_error(ts_tree_root_node(tree)));
	CHECK(prints_as(tree, "(document (array (number) (number) (MISSING \"]\")))"));
	ts_tree_delete(tree);
}

// The keys of TEXT, found by a query.
static void queried(TSParser *parser) {
	static const char SOURCE[] = "(pair key: (string (string_content) @key))";
	static const char *const KEYS[] = {"name", "sizes"};
	uint32_t error_offset;
	TSQueryError error;
	TSQuery *query = ts_query_new(
			tree_sitter_json(), SOURCE, sizeof(SOURCE) - 1, &error_offset, &error);
	CHECK(query != NULL);
	if(!query)
		return;
	TSTree *tree = parse(parser, NULL, TEXT);
	TSQueryCursor *cursor = ts_query_cursor_new();
	ts_query_cursor_exec(cursor, query, ts_tree_root_node(tree));
	size_t found = 0;
	for(TSQueryMatch match; ts_query_cursor_next_match(cursor, &match); found++) {
		TSNode key = match.captures[0].node;
		uint32_t start = ts_node_start_byte(key), end = ts_node_end_byte(key);
		CHECK(found < 2 && end - start == strlen(KEYS[found]) &&
				!strncmp(&TEXT[start], KEYS[found], end - start));
	}
	CHECK(found == 2);
	ts_query_cursor_delete(cursor);
	ts_tree_delete(tree);
	ts_query_delete(query);
}

int main(void) {
	TSParser *parser = ts_parser_new();
	if(!ts_parser_set_language(parser, tree_sitter_json())) {
		printf("tree-sitter: FAILED: the library does not take the grammar's version\n");
		return 1;
	}
	whole(parser);
	pieces(parser);
	edited(parser);
	broken(parser);
	queried(parser);
	ts_parser_delete(parser);
	if(!failures)
		printf("tree-sitter: every check passed\n");
	return failures;
}
