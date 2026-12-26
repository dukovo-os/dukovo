# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The messages of examples/groceries.rs, a shopping list that AI clients
# can use.

grocery-add = Add
    .card = Add { $name } to the list
# ANCHOR: order
grocery-order = Order
    .card = Order { $item } from the shop
# ANCHOR_END: order
grocery-clear = Empty the List
    .card = Empty the list
grocery-list = List
grocery-window-refresh = Refresh
grocery-query-items = Read the list
    .card = what is on the list
grocery-query-ids = Read the list's numbers
    .card = the numbers of what is on the list
grocery-prompt-plan-dinners = Plan three dinners that use what is on my list.
    .description = Plan dinners from the list
