# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

words-shelf = Shelf
words-books = { $count ->
    [one] 1 book
   *[other] { $count } books
}
books-search = Search
books-borrow = Borrow
words-loan-limit = You can borrow { $most } books at a time.
words-loan-reserved = Someone else reserved this book.
words-file = Holiday photos from the coast, second roll.zip
words-sending = Sending
words-keep-open = Keep this window open.
words-elapsed = 01:11
words-half = Half of the photos are sent. The rest follow in about a minute.
