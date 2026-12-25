# Nage's design

How Nage's pages are laid out and worded. Read this when a page is planned, built or worded.

The decisions behind each part, with what was rejected, are rows 244 to 259 of SPEC.md's decisions record, which the maintainer has confirmed, and rows 264 to 266 and 268 from milestone 3's planning, rows 271 to 282 from its first two slices and rows 288 and 290 from its slice 1a, which are provisional until they confirm them. Where this document and a row differ, the row holds. The pictures the design was chosen on are kept outside the repository.

## 1. The principles

1. Nage has a design of its own from end to end.
2. I always know where a thing lives.
3. Phones and computers are two designs. The phone is for quick looks and small changes; the computer is where the work gets done.
4. Every page says the least that still says it. Where nothing waits, nothing stands.
5. Everyday words, one word for one thing.
6. One yellow button a page: the next thing to do.
7. A line that names a thing leads to it.
8. A tap shows it landed, and Undo follows.
9. Nage remembers and offers: a box completes as I type, a shop brings its category.
10. Everyone sees everything; a switch narrows a list to whose it is.

The eighth also means that a line or a button shows at once that it was pressed. The list stays open (row 258). A better design found while a page is planned or built is shown to the maintainer with a picture, and the decision is theirs.

## 2. Two designs

A phone and a computer are two designs, not one page at two widths (row 245).

| | A phone | A computer |
|---|---|---|
| It is for | a look and a small change | the work |
| The rooms | a bar fixed at the bottom of every page with rooms, a form included | a rail at the left that unfolds the room in view, with a count where something waits |
| A person's own things | behind their initial, in a circle of their colour, at the top right | behind their name, at the rail's foot |
| Sign out | on the page behind the name | at the rail's foot, under the name |
| It offers | Home, an account with its entries, the newest entries, the month's report as a look, adding an entry, To sort, To review | every place |
| It does not offer | Import, formats, rules, the tags' page; a quiet line says they need a bigger screen | |

- A narrow window on a computer shows the phone's design.
- A page without a phone design still must not scroll sideways.
- A page's content may differ by device. What only one device shows is a block marked for it, and such a page's text is proven once for each (row 281).
- A question to the maintainer about a page names one device.

## 3. The map

Five rooms. The bar and the rail list the rooms, never the places, so they stop growing; a feature joins a room (row 244). The number after a place is the milestone it arrives with.

| Room | Its places |
|---|---|
| Home | the household's balances (2), as tiles from milestone 3 |
| Accounts | accounts and categories on one page (2), statements (9), holdings (26), the room left (28) |
| Entries | Import with its formats (3), No category (3, until To sort), To review (5), To sort (6), tags (6), rules (3), shops (7), search (12), owed back (22) |
| Reports | Where the money went (3), net worth (10), trends (10), the year (11), tax (12, with the estimate from 29) |
| Plans, from milestone 16 | what is coming (16 and 17), limits (18), goals (20), loans (21), the long view (23), the plan (24) |
| Behind a person's name | You: the username (3), appearance and change password (2), the second step, a colour and an order of one's own (33). Household: people and settings (15), books (32), history (34). Then Sign out, on a phone alone: a computer's rail holds it (rows 277 and 278). The version line, which opens About (4), ends this page on a phone and the rail on a computer |

A room with one place opens that place. A room stands on a device once it has a place that device offers: Home and Accounts first, Entries on a computer with the formats page and on a phone with No category, Reports with the first report (row 268). A loan's facts stand on its account's page. A place this list does not name is given a room when its milestone is planned.

A page with rooms marks the one it belongs to, a form included; the page behind the name and Change password mark the name or the initial, and Page not found marks none. Sign-in, set-up and the pages Nage is already set up, Form not accepted, Form too large and Nage is busy show the mark and Nage alone (rows 277 and 279).

## 4. The pattern of a page

Decision 130's pattern stands: a list, one page for each thing with its actions, a trail that leads back, messages at the top. The design session added:

- **One yellow button.** It is the next thing to do. On a computer, Home's follows the month: import, sort, review, statements, then none. On a phone Home's button adds an expense, from milestone 6.
- **A line leads on.** A line or a tile that names a thing leads to it.
- **Whose** (rows 246 and 264). Over every list that can hold more than one person's things a switch says whose it shows: Everyone, Joint and each person, several at once. It starts on Everyone and is remembered for the person. It is a filter, never a wall. Home is always the household's. Over a list of things that wait, each pill carries its count. When it narrows a list, every sum on the list follows the pick, so Joint and each person add up to Everyone; one pick serves every list (row 264).
- **Home** (row 247). A rectangle of tiles on both devices; a new look joins as a tile. On a phone one screen, the counts that wait first. On a computer three tiles across, the month's work two tiles wide. On a computer's first evening a Start here tile lists the four things done once, and goes for good when they are done.
- **Nothing where nothing waits.** A place with nothing waiting shows no count and no line; a Whose pill keeps its count, zero included. The one exception: the month's tile stays, ticked, when its steps are done.
- **After a change.** A short line names the thing: Opening balance saved. One change to an entry is followed by Undo; the Undo of many at once comes with milestone 7; an account's change is changed back (row 257).
- **A page that asks first looks first** (row 275). Archive Chequing? is asked only when it can be done. When it cannot, the page says why and offers Back alone: Not yet. It holds 2,450.00, and only an account at zero can be archived. A category's archive page adds that its entries stay in every report.
- **When two people changed the same thing** (row 275). The page shows what is saved and offers Save mine and Cancel.
- **An account's page** (row 250). On a computer everything is in view: the entries at the left; the balance, the facts and every action at the side. On a phone it is the balance and the entries, with the rare actions behind one word, Change.
- **A category on a phone.** A list offers a pick only where a category is missing. A wrong one is fixed on the entry's own page.
- **Boxes complete** (row 255). A box that names a thing offers what the household used before as one types, the likeliest first. The list is the browser's own.
- **Keys** (row 254). The browser's own: Enter accepts, Tab moves on, typing in a category box picks. Nage has no script of its own.

The pages of milestones 3 to 6 are described in rows 252 to 256: Import and formats, Where the money went, To sort, typing an entry, To review.

## 5. The words

One word for one thing, and the least that still says it (row 248).

| Nage says | and not |
|---|---|
| Import | bring in |
| format | profile, layout |
| entry | transaction |
| No category | Uncategorized |
| To sort, To review | to check, queue |
| New, Already there, Left out (an import's counts) | created, duplicates, skipped |
| Same one, Keep both (a possible double) | skip, yes, no |
| Still coming (a transfer that waits) | leave |
| sub-account, sub-category | inside, as a name for the thing |
| on a bigger screen | at a computer |

- **A button** carries one or two words. A form's yellow button is one word (Create, Save, Archive, Import), with Cancel beside it. On a phone the yellow button stands first and Cancel is always the last button; a rare second action, such as Remove on the opening balance form, shares Cancel's line, at its left (rows 275 and 276). An account's actions read Change account, Opening balance, Add sub-account, Copy account (from milestone 7, row 266), Archive.
- **A refusal** has two parts (row 274): at the top what was not done and how many boxes need a change (Not created. One box needs a change.), and one line under the box (Expenses already has Groceries. Pick another name.). A line leaves out what the page already makes plain: Type a name. It names a rule only when the rule is the cause. The line for a name in use (row 288) stands under Name and ends with what the form can change: for a new account under Assets, Pick another name or owner. When the save changes the owner alone, the line stands under Owner and always says whose the other account is, Joint included: Assets already has Chequing · Joint. Pick another owner or name. A refusal that belongs to no box stands at the top alone.
- **An explanation** stands where it is needed and nowhere else: one hint under the box it explains.
- **A page that only says something** is a heading, one line and one button. The button reads Home wherever it leads to the home page (row 279).
- **A place** is written with a small angle between its parts, like the sign the trail draws: Savings › Emergency fund. No page shows a colon, and no new name can hold an angle or a middle dot (row 272). The section's name leads only where the page does not already say it (rows 265 and 273).
- **A person's name**, where a pill cannot stand, follows the part that is theirs after a middle dot, and only where it differs from the part before: Chequing · Sam, Wallet · Alex › Coins. A joint account stands bare; inside a person's account it says Joint: Wallet · Alex › Trip kitty · Joint. A pick list is such a place (rows 265 and 273), and so is the line for a name in use where it stands under Name (row 288): Assets already has Chequing · Sam. Under Owner that line always writes the person or Joint. Where two people share a display name, the username follows it in brackets: Chequing · Sam (sam), Chequing · Sam (samuel). The Owner box does the same, and when two people changed the same account, so does the line Owner under Saved now. A pill keeps the display name alone, and so does Home's list until the tiles replace it (row 290).
- **A category on a phone's line** is its own name, Groceries. Its whole place stands on the entry's page and in a pick list (row 265).

## 6. Dates and amounts

Rows 249 and 280.

- A page shows a date as 27 Nov, with the year when it is not this year: 27 Nov 2025. On a phone the weekday stands over each day's entries: Fri 27 Nov.
- A box a person types in, a file, the log and the terminal keep 2026-11-27.
- The box for a day is the browser's own: it shows the day the device's way and sends 2026-11-27 (rows 141 and 280).
- On a computer a list of entries has two columns, Out and In.
- On a phone an amount carries its sign: a plus for money into that account, a minus for money out of it.
- A balance carries no sign. Its heading says whether the household has it or owes it.
