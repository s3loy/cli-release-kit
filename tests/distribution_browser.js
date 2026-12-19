// Loaded only by the offline HTML fixture in distribution_observation.rs.
(() => {
  const get = id => document.getElementById(id);
  const assert = (ok, message) => {
    if (!ok) throw new Error(message);
  };
  const search = (text, count) => {
    get("query").value = text;
    get("query").dispatchEvent(new Event("input"));
    assert(get("rows").children.length === count, "wrong row count for " + text);
  };
  try {
    if (document.documentElement.lang !== "en") get("lang").click();
    const overview = get("overview").textContent;
    assert(overview.includes("Saved response") && overview.includes("Publication not confirmed"),
      "an offline hash match cannot confirm a release");
    get("views").children[1].click();
    search("published", 0);
    search("matched", 1);
    get("views").children[2].click();
    search("exact", 1);
    for (const raw of ["published", "matched"]) {
      search(raw, 1);
      assert(!get("rows").querySelector(".pass"), "unrecognized status received a positive label");
      get("rows").querySelector("button").click();
      assert(get("details").textContent.includes("Other (" + raw + ")"), "raw status lost");
      get("close").click();
    }
    get("reset").click();
    const select = get("filters").querySelector("select");
    select.value = "newest";
    select.dispatchEvent(new Event("change"));
    get("lang").click();
    assert(get("rows").children.length === 1 && get("rows").textContent.includes("最新"),
      "language switch lost the selected status");
    document.body.dataset.browserCheck = "passed";
  } catch (error) {
    document.body.dataset.browserCheck = error.message;
  }
})();
