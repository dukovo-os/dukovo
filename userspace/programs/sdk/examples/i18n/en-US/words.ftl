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
words-sending = Sending
words-keep-open = Keep this window open.
words-half = Half of the photos are sent. The rest follow in about a minute.
