// The mark of each file an ask pins or a notice delivers (`asks/FileTabs.tsx`), told by its type: a picture's, a table's, a
// clip's, else a document's. A CAD drawing is typed `image/` but is no picture.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { fileIcon } = await load("asks/FileTabs", { "../ui": "const Ic = null;" });

test("a file's tab wears its type's mark: a drawing a document's, a picture a picture's, a sheet a table's", () => {
  for (const [media, icon] of [
    ["image/vnd.dxf", "i-doc"],
    ["Image/X-DXF; charset=utf-8", "i-doc"],
    ["image/vnd.dwg", "i-doc"],
    ["image/png", "i-img"],
    ["image/svg+xml", "i-img"],
    ["text/csv", "i-tbl"],
    ["text/csv; charset=utf-8", "i-tbl"],
    ["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "i-tbl"],
    ["application/vnd.ms-excel", "i-tbl"],
    ["video/mp4", "i-play"],
    ["application/pdf", "i-doc"],
    ["", "i-doc"],
  ])
    assert.equal(fileIcon(media), icon, media || "no type");
});
