"use strict";
const $ = id => document.getElementById(id);
const {artifacts, github, repology} = JSON.parse($("data").textContent);
const remote = new Map((github?.assets || []).map(a => [a.name, a]));
const files = new Map(artifacts.map(a => [a.name, a]));
const products = [...new Set(artifacts.map(a => a.product))];
const versions = [...new Set(artifacts.map(a => a.version))];
const seen = repology?.packages || [];
const projectNotFound = repology?.project_status === "not_found";
const missing = (projectNotFound ? [] : repology?.missing_repositories || []).map(repo => ({repo, absent:true}));
const repositories = [...missing, ...seen];
let language = navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en";
let view = artifacts.length ? "local" : "repos";
const t = (en, zh) => language === "zh" ? zh : en;
const el = (tag, value, cls) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (value != null) node.textContent = value;
  return node;
};
const labels = {
  published:["Full release","正式版"], prerelease:["Pre-release","预发布"], draft:["Draft","草稿"],
  unpublished:["Unpublished","未发布"], not_found:["No public release found","未找到公开发布"],
  matched:["Hash matched","摘要匹配"], missing:["Missing","缺少文件"], extra:["Remote only","仅远端有"],
  size_mismatch:["Size differs","大小不同"], digest_mismatch:["Hash differs","摘要不同"],
  unverified:["No digest","缺少摘要"], not_uploaded:["Upload incomplete","上传未完成"],
  unchecked:["Not checked","未查询"], exact:["Exact match","版本相同"], different:["Different","版本不同"],
  live:["Online check","在线查询"], offline:["Saved response","离线快照"],
  emulated:["Emulated CPU","模拟架构"], native:["Matching CPU","原生架构"]
};
const label = key => Object.hasOwn(labels, key) ? t(...labels[key]) : key;
const observed = source => source.observed_at_unix
  ? label(source.mode) + " " + new Date(source.observed_at_unix * 1000).toISOString().replace("T"," ").replace(".000Z"," UTC")
  : label(source.mode);
const status = key => {
  const tone = ["matched","exact"].includes(key) ? "pass"
    : ["missing","digest_mismatch","size_mismatch","not_uploaded","different","unverified"].includes(key) ? "warn" : "";
  return el("span", label(key), "status " + tone);
};
// Keep upstream strings separate from release, comparison and watchlist states.
const repoLabels = {
  newest:["Newest","最新"], outdated:["Outdated","落后"], rolling:["Rolling","滚动版"],
  devel:["Development","开发版"], legacy:["Legacy","旧版"], unique:["Unique","独有版本"],
  unknown:["Unknown","未知"]
};
const repoKey = key => Object.hasOwn(repoLabels, key) ? key : "raw:" + key;
const state = a => a.absent ? "absent" : repoKey(a.status || "unknown");
const repoLabel = key => key === "absent" ? t("Not observed","未观察到")
  : key.startsWith("raw:") ? t("Other","其他") + " (" + key.slice(4) + ")" : t(...repoLabels[key]);
function repoStatus(a) {
  const key = state(a);
  const tone = key === "newest" ? "pass" : ["absent","outdated"].includes(key) ? "warn" : "";
  return el("span", repoLabel(key), "status " + tone);
}
const confirmed = a => github.source.mode === "live" && github.release_status === "published"
  && a.published && a.status === "matched" && files.has(a.name);
const confirmedCount = (github?.assets || []).filter(confirmed).length;
const confirmation = a => confirmed(a) ? t("Yes","是") : t("Not confirmed","未确认");
const publication = () => confirmedCount
  ? confirmedCount + t(" confirmed published"," 个包确认已发布")
  : t("Publication not confirmed","未确认发布");
const bytes = n => n == null ? "—" : n >= 1048576 ? (n / 1048576).toFixed(2) + " MiB"
  : n >= 1024 ? (n / 1024).toFixed(1) + " KiB" : n + " B";
const version = a => a.version + (a.revision == null ? "" : "-" + a.revision);
function localText(value) {
  if (language !== "zh") return value;
  return value.replace("Linux rehearsal","Linux 本地验收")
    .replace("Archive members and checksums","归档内容和校验值")
    .replace("Package inventory and checksums","包内文件和校验值")
    .replace("install, upgrade and remove","安装、升级和卸载")
    .replace("extract and run","解压和运行")
    .replace("policy-authorized collection","已通过策略验证的合并结果")
    .replace("local worker","本地执行结果")
    .replace("verified","已核验");
}
const match = a => a.exact_match == null ? null : a.exact_match ? "exact" : "different";
const button = (name, action) => {
  const b = el("button", name);
  b.type = "button";
  b.addEventListener("click", action);
  return b;
};
function detail(title, kind, pairs) {
  $("kind").textContent = kind;
  const content = $("content");
  const heading = el("h2", title);
  heading.id = "detail-name";
  const list = el("dl");
  content.replaceChildren(heading, list);
  for (const [key, value] of pairs) {
    if (value == null || value === "") continue;
    const dd = el("dd");
    dd.append(value);
    list.append(el("dt", key), dd);
  }
  $("details").showModal();
  $("details").scrollTop = 0;
  return content;
}
function packageInfo(a) {
  const g = remote.get(a.name);
  const items = Object.entries(a.files);
  const content = detail(a.name, t("Package contents","包内文件"), [
    [t("Product","项目"),a.product], [t("Version","版本"), version(a)], [t("Target","目标"),a.target],
    [t("Size","大小"), a.size.toLocaleString() + " B"], ["SHA-256",el("code",a.sha256)],
    [t("Source","源码标识"), el("code",a.source_id)], [t("Evidence","本地依据"), localText(a.evidence)],
    [t("Execution","运行环境"), a.emulated == null ? null : label(a.emulated ? "emulated" : "native")],
    ["GitHub", label(g?.status || "unchecked")], [t("Remote hash","远端摘要"),g?.remote_sha256 ? el("code",g.remote_sha256) : null]
  ]);
  if (a.checks.length) {
    const checks = el("ul");
    a.checks.forEach(c => checks.append(el("li", localText(c))));
    content.append(el("h3",t("Recorded checks","检查记录")), checks);
  }
  content.append(el("h3",t("Files","文件") + " (" + items.length + ")"));
  for (const [path, file] of items) {
    const box = el("details");
    const summary = el("summary",path);
    summary.append(el("small",bytes(file.size) + " · " + file.mode.toString(8).padStart(4,"0")));
    box.append(summary,el("code",file.sha256));
    content.append(box);
  }
}
function releaseInfo(a) {
  const local = files.get(a.name);
  detail(a.name, "GitHub", [
    [t("Release","发布"),github.repository + " / " + github.tag],
    [t("Release type","发布类型"),label(github.release_status)],
    [t("Full release confirmed","确认正式发布"),confirmation(a)],
    [t("Observation","数据来源"),label(github.source.mode)], [t("Published at","发布时间"), github.published_at],
    [t("Comparison","核对结果"),status(a.status)], [t("Local size","本地大小"),bytes(local?.size)],
    [t("Remote size","远端大小"),bytes(a.remote_size)],
    [t("Local SHA-256","本地摘要"),local && el("code",local.sha256)],
    [t("Remote SHA-256","远端摘要"),a.remote_sha256 && el("code",a.remote_sha256)],
    [t("Response SHA-256","响应摘要"),el("code",github.source.response_sha256)]
  ]);
}
function repoInfo(p) {
  detail(p.repo, "Repology", [
    [t("Project","项目"),repology.project], [t("Section","分区"),p.subrepo],
    [t("Package","包名"),p.display_name], [t("Source package","源码包"),p.srcname],
    [t("Binary package","二进制包"),p.binname], [t("Binary packages","包含的包"),p.binnames?.join(", ")],
    [t("Version","版本"),p.version], [t("Original version","仓库原始版本"),p.origversion],
    [t("Status","仓库状态"),repoStatus(p)], [t("Raw status","原始状态"),p.status],
    [t("Compare to","对照版本"),repology.requested_version],
    [t("Exact match","精确匹配"),match(p) ? status(match(p)) : null],
    [t("Response SHA-256","响应摘要"),el("code",repology.source.response_sha256)]
  ]);
}
function columns() {
  const row = el("tr");
  const titles = view === "local"
    ? [t("Package file","包文件"),t("Format","格式"),t("Architecture","架构"),t("Version","版本"),t("Size","大小"),"GitHub"]
    : view === "github"
    ? [t("Asset","发布文件"),t("Local size","本地大小"),t("Remote size","远端大小"),t("Comparison","核对结果"),t("Full release confirmed","确认正式发布")]
    : [t("Repository","仓库"),t("Package","包名"),t("Version","版本"),t("Original version","原始版本"),"Repology"];
  if (view === "repos" && repology.requested_version) titles.push(t("Exact match","精确匹配"));
  for (const key of titles) row.append(el("th",key));
  $("columns").replaceChildren(row);
  return titles;
}
function rowFor(a, headers) {
  const row = el("tr");
  const add = (value, sub) => {
    const cell = el("td");
    cell.dataset.key = headers[row.children.length];
    cell.append(value ?? "—");
    if (sub) cell.append(el("small",sub));
    row.append(cell);
  };
  if (view === "local") {
    const context = a.evidence === "Linux rehearsal"
      ? t("Tested on ","已验收 ") + a.checks.map(c => c.split(" · ")[0]).join(t(", ","、"))
      : localText(a.evidence);
    add(button(a.name, () => packageInfo(a)), Object.keys(a.files).length + t(" files"," 个文件") + " · " + context);
    add(a.format);
    add(a.arch,a.emulated == null ? null : label(a.emulated ? "emulated" : "native"));
    add(version(a));
    add(bytes(a.size));
    add(status(remote.get(a.name)?.status || "unchecked"));
  } else if (view === "github") {
    add(button(a.name, () => releaseInfo(a)),a.remote_state);
    add(bytes(files.get(a.name)?.size));
    add(bytes(a.remote_size));
    add(status(a.status));
    add(confirmation(a));
  } else {
    add(button(a.repo, () => repoInfo(a)),a.subrepo);
    add(a.display_name);
    add(a.version);
    add(a.origversion);
    add(repoStatus(a));
    if (repology.requested_version) add(match(a) ? status(match(a)) : null);
  }
  return row;
}
let filters = [];
function filter(title, items, getter, translate = value => value) {
  const choices = [...new Set(items.map(getter).filter(Boolean))].sort();
  if (!choices.length) return;
  const select = el("select");
  select.setAttribute("aria-label", title);
  select.add(new Option(title,""));
  for (const name of choices) select.add(new Option(translate(name), name));
  select.onchange = draw;
  $("filters").append(select);
  filters.push({select, getter});
}
function matchesQuery(a, query) {
  const includes = value => value != null && value.toLowerCase().includes(query);
  if (view === "repos") {
    const comparison = match(a);
    return [a.repo, a.subrepo, a.display_name, a.srcname, a.binname, a.version, a.origversion,
      a.status, repoLabel(state(a)), comparison, comparison && label(comparison)].some(includes)
      || a.binnames?.some(includes);
  }
  if (view === "github") {
    return [a.name, a.remote_state, a.status, label(a.status), a.remote_sha256, files.get(a.name)?.sha256,
      confirmed(a) ? t("Published","已发布") : confirmation(a)].some(includes);
  }
  const comparison = remote.get(a.name)?.status || "unchecked";
  return [a.name, a.product, a.target, a.arch, a.format, version(a), a.sha256, a.source_id,
    localText(a.evidence), comparison, label(comparison)].some(includes)
    || a.checks.some(check => includes(localText(check)))
    || Object.entries(a.files).some(([path, file]) => includes(path) || includes(file.sha256));
}
function draw() {
  const query = $("query").value.trim().toLowerCase();
  const rows = view === "local" ? artifacts : view === "github" ? github.assets : repositories;
  const active = filters.filter(f => f.select.value);
  const selected = rows.filter(a => active.every(f => f.getter(a) === f.select.value)
    && (!query || matchesQuery(a, query)));
  const headers = columns();
  const body = document.createDocumentFragment();
  for (const a of selected) body.append(rowFor(a,headers));
  $("rows").replaceChildren(body);
  $("count").textContent = selected.length + " / " + rows.length;
  $("empty").hidden = selected.length > 0;
  $("empty").textContent = rows.length
    ? t("No matches. Clear a filter or change the search.","没有匹配项，请调整搜索或清除筛选。")
    : projectNotFound
    ? t("The project lookup returned HTTP 404.","项目查询返回 HTTP 404。")
    : t("No package versions were observed in this response.","本次响应中没有观察到仓库版本。");
  $("reset").hidden = !query && !active.length;
  $("query").disabled = !rows.length;
}
function openView(next) {
  view = next;
  filters = [];
  $("views").replaceChildren();
  $("filters").replaceChildren();
  const views = [];
  if (artifacts.length) views.push(["local", t("Packages","本地包"), artifacts.length]);
  if (github) views.push(["github",t("GitHub matches","GitHub 匹配"),github.matched_count]);
  if (repology) views.push(["repos",t("Repositories","软件仓库"),repology.repository_count]);
  $("views").hidden = views.length === 1;
  for (const [id, name, count] of views) {
    const b = button(name, () => {
      $("query").value = "";
      openView(id);
      $("views").querySelector('[aria-pressed="true"]').focus();
    });
    b.setAttribute("aria-pressed",String(view === id));
    b.append(el("span",count));
    $("views").append(b);
    if (id === view) $("section-title").textContent = name;
  }
  let note = "";
  if (view === "local") {
    filter(t("All formats","全部格式"),artifacts,a => a.format);
    filter(t("All architectures","全部架构"),artifacts,a => a.arch);
    if (versions.length > 1 || artifacts.some(a => a.revision)) {
      filter(t("All versions","全部版本"),artifacts,version);
    }
  } else if (view === "github") {
    filter(t("All comparisons","全部结果"),github.assets,a => a.status,label);
    note = [github.repository, github.tag, observed(github.source), label(github.release_status),
      github.matched_count + t(" matching assets"," 个匹配文件"), github.extra_count + t(" remote only"," 个仅远端有"),
      publication()].join(" · ");
  } else {
    filter(t("All statuses","全部状态"),repositories,state,repoLabel);
    filter(t("All versions","全部版本"),repositories,a => a.version);
    if (repology.requested_version) filter(t("Version comparison","版本比较"),repositories,match,label);
    note = [repology.project, observed(repology.source),
      projectNotFound ? t("HTTP 404 · Repository versions unavailable","HTTP 404 · 无法查询仓库版本")
        : repology.package_count + t(" records"," 条记录")].join(" · ");
    if (repology.requested_version) note += t(" · Comparing with "," · 对照版本 ") + repology.requested_version;
    if (missing.length) note += " · " + missing.length + t(" watched repositories missing"," 个关注的仓库未出现");
  }
  $("context").textContent = note;
  const placeholder = view === "repos" ? t("Search repositories or packages","搜索仓库、包名或版本")
    : t("Search names, files or checksums","搜索包名、文件或校验值");
  $("query").placeholder = placeholder;
  $("query").setAttribute("aria-label", placeholder);
  const url = view === "repos" ? repology.source.versions_url
    : view === "github" && github.release_status !== "not_found" ? github.release_url : null;
  $("origin").hidden = !url;
  if (url) {
    $("origin").href = url;
    $("origin").textContent = view === "repos" ? t("Open Repology","在 Repology 查看") : t("Open GitHub","在 GitHub 查看");
  }
  draw();
}
function refresh() {
  document.documentElement.lang = language;
  const name = products.length === 1 ? products[0] : products.length ? t("Workspace packages","工作区软件包") : repology.project;
  $("brand-label").textContent = t("Distribution","分发清单");
  $("name").textContent = name;
  $("version").hidden = versions.length !== 1;
  $("version").textContent = versions[0] || "";
  document.title = name + " · " + $("brand-label").textContent + " · relship";
  const overview = [];
  if (artifacts.length) {
    overview.push(artifacts.length + t(" local packages"," 个本地包"));
    if (github) {
      const source = github.source.mode === "offline" ? label("offline") + " · " : "";
      const result = github.release_status === "published"
        ? github.matched_count + t(" matching assets"," 个匹配文件") : label(github.release_status);
      overview.push("GitHub · " + source + result + " · " + publication());
    } else {
      overview.push(t("GitHub not checked","未查询 GitHub"));
    }
  }
  overview.push(projectNotFound ? "Repology · HTTP 404"
    : repology ? repology.repository_count + t(" repositories observed"," 个仓库有记录")
    : t("Repology not checked","未查询 Repology"));
  if (!artifacts.length && repology) {
    for (const [key, count] of Object.entries(repology.status_counts)) {
      overview.push(count + " " + repoLabel(repoKey(key)));
    }
  }
  $("overview").textContent = overview.join("  /  ");
  $("limits").textContent = t("Snapshot only. Local checks and repository versions do not prove publication.",
    "本页是结果快照。本地验收和仓库版本记录都不能证明这些文件已经发布。");
  $("lang").textContent = t("中文","English");
  $("close").setAttribute("aria-label", t("Close","关闭"));
  $("reset").textContent = t("Clear filters","清除筛选");
  openView(view);
}
$("lang").onclick = () => {
  const values = filters.map(f => f.select.value);
  language = t("zh","en");
  refresh();
  filters.forEach((f,i) => { f.select.value = values[i]; });
  draw();
};
$("query").oninput = draw;
$("reset").onclick = () => {
  $("query").value = "";
  for (const f of filters) f.select.value = "";
  draw();
  $("query").focus();
};
$("close").onclick = () => $("details").close();
refresh();
