# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

recipe-add = Add recipe
recipe-count = { $count ->
    [0] No recipes
    [one] { $count } recipe
   *[other] { $count } recipes
}

chore-type = New task
chore-add = Add task
chore-finish = Finish task
chore-count = { $count ->
    [0] No tasks to do
    [one] { $count } task to do
   *[other] { $count } tasks to do
}
chore-finished = Finished { $title }
chore-nothing-typed = Type the task first.
chore-none = There are no tasks to do.
chore-many = That is a lot for one day.
chore-warning = Warning
chore-hint = What needs doing?

shelf-add = Add book
shelf-owned = { $count ->
    [0] No books on the shelf
    [one] { $count } book on the shelf
   *[other] { $count } books on the shelf
}
shelf-wished = { $count ->
    [0] No books wished for
    [one] { $count } book wished for
   *[other] { $count } books wished for
}

folder-inbox = Inbox
folder-read-all = Mark all read
folder-unread = { $count ->
    [0] No unread messages
    [one] { $count } unread message
   *[other] { $count } unread messages
}

cooking-metric = Metric units
cooking-awake = Keep screen on
preferences-save-list = Save shopping list

feed-follow = Follow feed
feed-none = No feed is open
feed-followed = You follow this feed
feed-followed-by = { $client } follows this feed

quiz-damaged = The results could not be read. They are kept as { $name }.
