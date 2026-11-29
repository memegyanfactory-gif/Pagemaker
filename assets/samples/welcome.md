# The Art of the Page

## Chapter One: A Drafting Table on a Screen

Before desktop publishing, a page was assembled by hand. Galleys of type came back from the typesetter on long strips of photographic paper, and a paste-up artist cut them apart with a scalpel, waxed the backs, and pressed them onto a board ruled in faint blue lines. Headlines were set separately. Photographs were sized with a proportion wheel and sent out to be screened. A single change to a paragraph near the top of a story could mean resetting and re-waxing everything beneath it.

The first page layout programs borrowed that whole world. The screen became the drafting table, the empty area around the page became a pasteboard where loose pieces could wait, and the mouse became the scalpel. What made the idea powerful was not that it copied the old craft, but that it removed its most tedious step: when text changed, the program flowed it again.

Text flow is the quiet heart of every layout program. A story begins in one frame and continues in the next, and the next, across columns and pages. Edit a sentence on the first page and the change ripples forward through every frame that follows. The designer decides where text may go; the program decides exactly where each line breaks.

## Chapter Two: How a Line Is Made

A line of justified text looks simple, but it is the result of many small decisions. Each word has a fixed width. The spaces between words can stretch a little or shrink a little. Some long words can be broken with a hyphen. The task is to choose break points so that every line in the paragraph is filled, while keeping the spaces as even as possible from one line to the next.

A simple approach fills each line greedily: it keeps adding words until the next one will not fit, then moves on. This is fast, but it often produces one beautiful line followed by one with gaping holes. A better approach considers the whole paragraph at once. It looks at every possible set of breaks, scores each line by how far its spaces must stretch or shrink, adds a cost for hyphens and for sudden changes in tightness, and picks the arrangement with the lowest total cost.

The result is text with an even colour, the term typographers use for the overall greyness of a block of type. Good colour is what makes a page feel calm. Rivers of white space wandering down a column, stacks of hyphens at the right edge, and a short word stranded alone on the last line all disturb it.

There are other rules a careful compositor follows:

- Never leave a single line of a paragraph alone at the bottom of a column.
- Never leave a single line of a paragraph alone at the top of the next one.
- Keep a heading with at least the first lines of the text it introduces.
- Avoid more than two hyphenated lines in a row.

## Chapter Three: Pages of Every Size

The same words can be set on many different pages. A report may be printed on A4 or US Letter, a novel at five by eight inches, a cookbook as a square, a poster at A2. Each size calls for different margins, a different number of columns, and often a different type size. Changing the page should not mean starting over.

When the page size changes, every paragraph is composed again for its new measure, pages are added or removed, and running elements such as page numbers follow along. Nothing typed by the author is lost, because the words themselves are kept separately from the frames that display them.

1. Choose a page size from the list, or type your own.
2. Set the margins, columns and bleed.
3. Watch the story flow into the new pages.

> A page is a promise to the reader: everything here belongs together, and it has been arranged with care.

Printers ask for a little extra. Pictures that run to the edge of the page must extend past it, into an area called the bleed, so that a slight error when the paper is trimmed does not leave a thin white line. Instructions for the printer can sit even further out, in the slug. Neither area is part of the finished page, but both must be present in the file sent to press.

## Chapter Four: Words In, Pages Out

Most text does not begin life in a layout program. It arrives as a word-processing file, a plain text file, or a PDF that was never meant to be edited. The structure the author intended is in there somewhere: which lines are headings, which are list items, where the footnotes belong. Recovering that structure is the first step toward setting the text again on a new page.

Some documents state their structure plainly, with named styles for every heading. Others were formatted by hand, with headings made by pressing the bold button and lists made by typing numbers. A good importer reads both kinds, keeps every word exactly as written, and asks for help only where it is genuinely unsure.

Once the structure is known, the rest follows. Headings take heading styles, body text takes body styles, and the story flows into frames on pages of whatever size the reader needs. The author can still move any frame, change any style, and adjust any line by hand. The machine does the tedious work; the person makes the decisions.
