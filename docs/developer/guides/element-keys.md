<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Keys and roles

What each element does with the keys, and what a screen reader calls it. All of it is
there without a line of yours. The role is also what a test finds an element by:
`app.click(Role::Button, "Save")`.

Left and Right are written as for a language that reads from left to right. In Arabic or
Hebrew they change places. "Pick" is what a click does.

## In every window

| Keys | What they do |
| --- | --- |
| Tab, Shift+Tab | Go to the next control, or back |
| F6, Shift+F6 | Go to the next part of the window, such as a pane, or back |
| F10, or Alt alone | Go to the menu bar |
| Alt and an underlined letter | Pick the control with that letter |
| Menu, Shift+F10 | Open the menu of what has the focus |
| Enter in a dialog | Picks its main button |
| Escape | Closes a popup, cancels a dialog, goes back a page |

Things that belong together are one stop for Tab, and the arrows move among them: a list,
a tool bar, a set of tabs, the buttons of a `choice`.

## Pressing

| Element | Role | Keys |
| --- | --- | --- |
| `button` | `Button` | Enter and Space press it |
| `menu_button` | `PopupButton` | Enter, Space and Alt+Down open the menu |
| `split_button` | `PopupButton` | Enter and Space run its command, Alt+Down opens the menu |
| `popover_button` | `PopupButton` | Enter and Space open the popover, Escape closes it |
| `disclosure` | `Button` | Enter and Space show and hide what is under it |
| `next_keys` | `Button` | Enter and Space begin, and the keys pressed next are the answer |

A button that opens something, a disclosure among them, is also read as expanded or
collapsed.

## Choosing

| Element | Role | Keys |
| --- | --- | --- |
| `toggle` | `CheckBox` | Enter and Space turn it on and off |
| `choice` | `RadioGroup` | Arrows pick the one beside |
| `choices` | `Group` | Tab goes to each check box in it, Enter and Space turn one on and off |
| `slider` | `Slider` | Arrows move by a step, Page Up and Page Down by a larger one, Home and End to the ends |
| `range_slider` | `Slider` | Tab goes to each of the two thumbs, and the keys of a slider move it |
| `filter_chip` | `ToggleButton` | Enter and Space press it; Delete and Backspace take one with a cross away |
| `picture_compare` | `Slider` | With `.slider()`, arrows move the line by a hundredth, Page Up and Page Down by a tenth, Home and End to the sides |
| `rating` | `Slider` | Arrows move by a star, 1 to 5 set that many, Home and End go to the ends |
| `calendar` | `Grid` | Arrows move by a day and a week, Page Up and Page Down by a month, Home and End within the week; Enter and Space pick |

The look changes some of it. A toggle with `.switch()` is a `Switch`, and one with
`.as_button()` or `.as_option()` a `ToggleButton`. In a choice with `.segmented()` the arrows
only move, and Space picks. A choice with `.combo()` is a `ComboBox`: Up or Down opens its
list, letters find a line, Enter picks it, and Escape leaves the choice as it was. A chip with
`.removable()` is a `Button`, and one with `.menu()` a `PopupButton`.

## Typing

| Element | Role | Keys |
| --- | --- | --- |
| `text_field` | `TextField` | Enter submits the text |
| `search_field` | `SearchField` | Enter submits the text, Escape empties the field |
| `password_field` | `PasswordField` | Enter submits the text |
| `text_area` | `TextField` | Enter begins a new line |
| `text_editor` | `TextField` | Enter begins a new line |
| `code_editor` | `TextField` | Tab and Shift+Tab indent, and F6 leads out of it |
| `number_field` | `SpinButton` | Up and Down change the number by a step |
| `stepper` | `SpinButton` | Up and Down change the number by a step |
| `combo_field` | `ComboBox` | Alt+Down shows the suggestions, Up and Down go through them, Enter takes one, Escape closes them |
| `token_field` | `TextField` | Enter makes a token of the text; Backspace at the start selects the last token, and again removes it |
| `date_field` | `DateField` | Left and Right go to the day, the month or the year, Up and Down change it, digits and the first letters of a month set it; Alt+Down opens a calendar, Escape closes it |
| `date_range_field` | `DateField` | As a date field, for each of the two days; Tab goes from one to the other |
| `time_field` | `TimeField` | Left and Right go to the hour or the minutes, Up and Down change them, digits set them |
| `shortcut_field` | `Button` | Enter and Space begin, and the keys pressed next are the shortcut; Backspace sets none and Escape leaves it as it was |
| `font_field` | `ComboBox` | Enter, Space and Down open the list, with the keyboard in its search; Up and Down go through the fonts, Enter takes one, Escape closes the list |
| `color_well` | `Button` | Enter and Space open the chooser, where the arrows move in the field and on its bars, with Shift ten times as far; Enter closes it, Escape takes back the color from before; Ctrl+C and Ctrl+V copy and paste the code |
| `file_field` | `Button` | Enter and Space open the system's chooser; Delete and Backspace take the file away where `.clearable()` lets them |
| `folder_field` | `Button` | As for `file_field`, with the chooser of folders |

Every field of text has the keys of text too. Ctrl with an arrow goes by a word, Home and End to the
ends of the line, and Shift with any of them selects. Ctrl+Backspace deletes a word. Ctrl+A,
Ctrl+C, Ctrl+X, Ctrl+V and Ctrl+Z do what they do everywhere.

## Many things

| Element | Role | Keys |
| --- | --- | --- |
| `list` | `List` | Up and Down, Page Up and Page Down, Home and End go through the rows, letters find one, Enter opens it, F2 renames it |
| `grid_list` | `Grid` | As in a list, and Left and Right too |
| `table` | `Table` | As in a list; on a header Enter sorts, Shift with Left or Right sets its width, and Alt with Left or Right moves it |
| `tree` | `Tree` | As in a list; Right opens a branch, Left closes it, and `*` opens it with every branch in it |
| `diff_editor` | `List` | F7 and Shift+F7 go from change to change; arrows, Page Up, Page Down, Home and End move as in an editor, and with Shift select; Space ticks the lines, and Enter chooses them; on a heading or a fold Left and Right go through what it offers, and Enter and Space press it; Ctrl+F opens a find bar, and F3 and Shift+F3 go from match to match |

Where a person can select several, Shift with an arrow selects up to there, Ctrl with an
arrow moves and selects nothing, Space selects or lets go, Ctrl+A selects all and
Ctrl+Shift+I all the others. In a list whose rows can be moved, Alt+Up and Alt+Down move
them. In a list with `.ticks()`, Space ticks the rows that are selected, or lets them go.

## Ways through an app

| Element | Role | Keys |
| --- | --- | --- |
| `tabs` | `TabList` | Left and Right, Home and End pick a tab; Ctrl+Tab picks the next one, from inside the page too |
| `nav_pane` | `List` | Up and Down, Home and End go through the places, Enter and Space open one |
| `breadcrumb` | `Navigation` | Tab goes to each link in it, Enter and Space follow one |
| `address_bar` | `Navigation` | Tab goes to each link in it, Enter and Space follow one |
| `command_bar!` | `Toolbar` | Left and Right, Home and End go through the buttons, Enter and Space press one |
| `menu_bar!` | `MenuBar` | Arrows go through the menus, letters find an item, Enter picks it, Escape closes the menu |
| `split!` | `Separator` | Left and Right move the line between two panes, Up and Down where one is below the other; Enter folds a pane that can fold |

A `nav_pane` with groups is a `Tree`, and Right and Left open and close a group.

## Things to read

These take no keys. A screen reader comes to them as it reads the window.

| Element | Role | What is read |
| --- | --- | --- |
| `text` | `Label` | Its words. With `.heading()` it is a `Heading`. |
| `image` | `Image` | Its description |
| `swatch` | `Image` | Its description |
| `progress` | `ProgressBar` | How far it is |
| `meter` | `Meter` | Its value, and whether that is low or high |
| `rating_shown` | `Meter` | How many stars of five |
| `info_bar` | `Status` | Its message, as soon as it shows. One for an error is an `Alert`, which is read before anything else. |
| `status_bar!` | `StatusBar` | What is in it |

A `graph_cell` is read with the row that it is in: its lane, and what begins, joins and parts
there.

## Your own elements

An element that you draw yourself says its role, and what the keys do with it, in its own
code: see [Drawing by hand](drawing.md). For the name, the description and the order in which things
are read, see [Accessibility](../../handbook/src/dukui-accessibility.md).
