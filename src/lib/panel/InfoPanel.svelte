<script lang="ts">
  import Combobox from "../ui/Combobox.svelte";
  import Select from "../ui/Select.svelte";
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, asCmdError, RATING_FIELD, type CommonValues, type ExtValue, type FieldInfo, type FieldType, type MediaDetail } from "../api";
  import { fmtBytes, fmtDate, fmtDuration } from "../format";
  import { i18n, t, type Key } from "../i18n.svelte";
  import Icon from "../ui/Icon.svelte";
  import Star from "../ui/Star.svelte";
  import { prefs } from "../prefs.svelte";
  import { onDestroy } from "svelte";
  import { broadcast, onSync } from "../sync";
  import { done } from "../toast.svelte";
  import type { FolderRef } from "../views/selection.svelte";

  /**
   * Metadata and editable extension fields (tags, rating, memo, custom) of the selection,
   * or of selected folders. A folder field can be applied to everything inside as well
   * (per field toggle): one by one, merging multi-valued fields and replacing single
   * values. Turning the toggle on applies what the folders already have.
   * `compact` hides the file name (the preview above already shows it).
   */
  let {
    ids,
    folders = [],
    onchanged,
    compact = false,
  }: { ids: number[]; folders?: FolderRef[]; onchanged?: () => void; compact?: boolean } = $props();

  /** The one folder shown, when exactly one is selected. */
  const folder = $derived(folders.length === 1 ? folders[0] : null);
  const ofFolders = $derived(folders.length > 0);

  /** Ratings in halves: the left half of a star is half a point. The backend rounds them down
   *  while this is off, so values are read again when it changes. */
  const halves = $derived(prefs.app?.experimental.half_ratings ?? false);
  function starValue(e: MouseEvent, key: string, n: number) {
    // `detail` 0: pressed with the keyboard.
    if (!halves || key !== RATING_FIELD || e.detail === 0) return n;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return e.clientX < r.left + r.width / 2 ? n - 0.5 : n;
  }

  let fields = $state<FieldInfo[]>([]);
  let detail = $state<MediaDetail | null>(null);
  /** Several items selected: the values they all share. */
  let common = $state<CommonValues | null>(null);
  let folderVals = $state<Record<string, ExtValue[]> | null>(null);
  let error = $state("");
  let notice = $state("");
  /** Fields whose folder edits also apply to everything inside. */
  let deep = $state<Record<string, boolean>>({});
  /** One target shows its values: a folder or a single item. */
  const one = $derived(ofFolders ? folder !== null : ids.length === 1);
  const many = $derived(ofFolders ? folders.length > 1 : ids.length > 1);

  const fieldName = (f: FieldInfo) => f.names.find(([l]) => l === i18n.locale)?.[1] ?? f.names[0]?.[1] ?? f.key;

  async function loadFields() {
    fields = await api.listFields().catch(() => []);
  }
  loadFields();

  $effect(() => {
    const list = ids;
    void halves;
    detail = null;
    if (list.length !== 1) return;
    const id = list[0];
    // Wait for the selection to settle before querying (fast arrow-key browsing).
    const timer = setTimeout(() => {
      api.mediaDetail(id).then((d) => {
        if (ids.length === 1 && ids[0] === id) detail = d;
      });
    }, 60);
    return () => clearTimeout(timer);
  });

  // Several items: what they share (each tag on all of them, the same rating everywhere).
  $effect(() => {
    const list = ids;
    void halves;
    common = null;
    if (ofFolders || list.length < 2) return;
    const timer = setTimeout(() => {
      api.commonValues(list).then((c) => {
        if (ids === list) common = c;
      });
    }, 60);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const f = folder;
    void halves;
    folderVals = null;
    notice = "";
    if (f) api.folderValues(f.sourceId, f.path).then((v) => folder === f && (folderVals = v)).catch(() => {});
  });

  // Another window edited values or fields.
  const unlisten = [
    onSync("media", () => {
      if (folder) {
        const f = folder;
        api.folderValues(f.sourceId, f.path).then((v) => folder === f && (folderVals = v)).catch(() => {});
      } else if (ids.length === 1) api.mediaDetail(ids[0]).then((d) => (detail = d));
      else if (ids.length > 1) {
        const list = ids;
        api.commonValues(list).then((c) => ids === list && (common = c));
      }
    }),
    onSync("fields", () => loadFields()),
  ];
  onDestroy(() => unlisten.forEach((p) => p.then((f) => f())));

  async function reload() {
    if (folder) folderVals = await api.folderValues(folder.sourceId, folder.path);
    else if (ids.length === 1) detail = await api.mediaDetail(ids[0]);
    else if (ids.length > 1) common = await api.commonValues(ids);
    onchanged?.();
  }

  async function run(f: () => Promise<unknown>) {
    error = "";
    notice = "";
    try {
      const n = await f();
      await reload();
      if (ofFolders && typeof n === "number" && n > 0) notice = t("info.appliedInside", { n: n.toLocaleString() });
    } catch (e) {
      error = asCmdError(e).message;
    }
  }

  /** Applies `edit` to every selected folder; returns the items changed inside. */
  async function editFolders(key: string, edit: Parameters<typeof api.editFolderValues>[3], recursive = !!deep[key]) {
    let n = 0;
    for (const f of folders) n += await api.editFolderValues(f.sourceId, f.path, key, edit, recursive);
    return n;
  }

  /** The change as a short phrase for the "done" message ("태그 'x' 추가"). */
  function describe(key: string, kind: "add" | "remove" | "set", vals: ExtValue[]) {
    const f = fields.find((x) => x.key === key);
    const field = f ? fieldName(f) : key;
    const show = (v: ExtValue) => {
      const s = String(v).replace(/\s+/g, " ");
      return s.length > 24 ? `${s.slice(0, 23)}…` : s;
    };
    if (kind === "add") return t("toast.add", { field, value: show(vals[0]) });
    if (kind === "remove") return t("toast.remove", { field, value: show(vals[0]) });
    if (f?.ty.type === "toggle") return t(vals.length ? "toast.on" : "toast.off", { field });
    if (!vals.length) return t("toast.clear", { field });
    return t("toast.set", { field, value: vals.map(show).join(", ") });
  }

  /** Runs one change and, once it is saved, says so (for every item or folder it went to). */
  async function notified<T>(what: string, work: Promise<T>): Promise<T> {
    const [n, inFolders] = ofFolders ? [folders.length, true] : [ids.length, false];
    const r = await work;
    done(what, n, inFolders);
    return r;
  }

  // Edits go to the selected items, or to the folders (and, per field, everything inside).
  function setVals(key: string, vals: ExtValue[]) {
    const what = describe(key, "set", vals);
    if (ofFolders) return notified(what, editFolders(key, { op: "set", value: vals }));
    return notified(what, api.setValues(ids, key, vals));
  }
  function addVal(key: string, v: ExtValue) {
    const what = describe(key, "add", [v]);
    if (ofFolders) return notified(what, editFolders(key, { op: "add", value: v }));
    return notified(what, api.addValue(ids, key, v));
  }
  function removeVal(key: string, v: ExtValue) {
    const what = describe(key, "remove", [v]);
    if (ofFolders) return notified(what, editFolders(key, { op: "remove", value: v }));
    return notified(what, api.removeValue(ids, key, v));
  }

  /** Turning "inside too" on also applies the values the folders already have. */
  function toggleDeep(key: string) {
    deep[key] = !deep[key];
    if (!deep[key]) return;
    run(async () => {
      let n = 0;
      for (const f of folders) {
        const vals = (await api.folderValues(f.sourceId, f.path))[key] ?? [];
        if (vals.length) n += await api.editFolderValues(f.sourceId, f.path, key, { op: "set", value: vals }, true);
      }
      return n;
    });
  }

  const values = (key: string): ExtValue[] =>
    (folder ? folderVals?.[key] : ofFolders ? undefined : many ? common?.values[key] : detail?.values[key]) ?? [];
  /** Several items selected and this field differs between them (shown as "multiple values"). */
  const mixed = (key: string) => many && !ofFolders && !!common?.mixed.includes(key);
  const single = (key: string) => values(key)[0];

  let tagInput = $state<Record<string, string>>({});
  function addTag(key: string) {
    const v = (tagInput[key] ?? "").trim();
    if (!v) return;
    tagInput[key] = "";
    run(() => addVal(key, v));
  }

  function setScalar(f: FieldInfo, raw: string) {
    const ty = f.ty.type;
    if (raw.trim() === "") return run(() => setVals(f.key, []));
    const v = ty === "text" ? raw : ty === "real" ? parseFloat(raw) : parseInt(raw, 10);
    if (typeof v === "number" && !isFinite(v)) return;
    run(() => setVals(f.key, [v]));
  }

  let adding = $state(false);
  let newName = $state("");
  let newType = $state<"text" | "integer" | "real" | "enum" | "ranged_int" | "toggle">("text");
  let newMin = $state(0);
  let newMax = $state(5);
  const typeLabels: Record<string, Key> = {
    text: "ftype.text",
    integer: "ftype.integer",
    real: "ftype.real",
    enum: "ftype.enum",
    ranged_int: "ftype.ranged_int",
    toggle: "ftype.toggle",
  };
  async function createField() {
    const name = newName.trim();
    if (!name) return;
    const ty: FieldType = newType === "ranged_int" ? { type: "ranged_int", min: newMin, max: newMax } : { type: newType };
    error = "";
    try {
      await api.createField([[i18n.locale, name]], [], ty);
      newName = "";
      adding = false;
      await loadFields();
      broadcast("fields");
    } catch (e) {
      error = asCmdError(e).message;
    }
  }
  async function deleteField(f: FieldInfo) {
    if (!(await ask(t("info.deleteField", { name: fieldName(f) }), { kind: "warning" }))) return;
    await api.deleteField(f.key);
    await loadFields();
    broadcast("fields");
    onchanged?.();
  }
</script>

<div class="info">
  {#if ids.length === 0 && !ofFolders}
    <p class="muted center">{t("panel.nothing")}</p>
  {:else}
    {#if folder}
      <section class="facts">
        <h3 class="title" title={folder.path}><Icon name="folder" size={14} /> {folder.path.split("/").at(-1)}</h3>
        <dl>
          <dt>{t("info.path")}</dt>
          <dd class="path">{folder.path}</dd>
          <dt>{t("info.items")}</dt>
          <dd class="tabular">{folder.count.toLocaleString()}</dd>
        </dl>
        <p class="muted small hint">{t("info.folderHint")}</p>
      </section>
    {:else if ofFolders}
      <section class="facts">
        <h3 class="title"><Icon name="folder" size={14} /> {t("sel.folders", { n: folders.length })}</h3>
        <dl>
          <dt>{t("info.items")}</dt>
          <dd class="tabular">{folders.reduce((a, f) => a + f.count, 0).toLocaleString()}</dd>
        </dl>
        <p class="muted small hint">{t("info.multiHint")}</p>
      </section>
    {:else if ids.length === 1 && detail}
      <section class="facts">
        {#if !compact}<h3 class="title" title={detail.rel_path}>{detail.name}</h3>{/if}
        <dl>
          <dt>{t("info.source")}</dt>
          <dd>{detail.source_name}</dd>
          <dt>{t("info.path")}</dt>
          <dd class="path">{detail.rel_path}</dd>
          <dt>{t("info.size")}</dt>
          <dd class="tabular">{fmtBytes(detail.size)}{detail.width ? ` · ${detail.width} × ${detail.height}` : ""}</dd>
          {#if detail.kind === "video"}
            <dt>{t("info.duration")}</dt>
            <dd class="tabular">{fmtDuration(detail.duration_ms) || "–"}</dd>
          {/if}
          <dt>{t("info.created")}</dt>
          <dd class="tabular">{fmtDate(detail.created_ms)}</dd>
          <dt>{t("info.modified")}</dt>
          <dd class="tabular">{fmtDate(detail.modified_ms)}</dd>
          <dt>{t("info.views")}</dt>
          <dd class="tabular">{detail.view_count}{detail.last_viewed_ms ? ` · ${fmtDate(detail.last_viewed_ms)}` : ""}</dd>
        </dl>
      </section>
    {:else if many}
      <section class="facts">
        <h3 class="title">{t("panel.selected", { n: ids.length.toLocaleString() })}</h3>
        <p class="muted small">{t("info.multiHint")}</p>
      </section>
    {/if}

    <section class="fields">
      {#each fields as f (f.key)}
        <div class="field">
          <div class="label">
            <span>{fieldName(f)}</span>
            {#if mixed(f.key)}
              <span class="mixed" title={t(f.ty.type === "enum" ? "info.mixedEnum.help" : "info.mixed.help")}
                >{t(f.ty.type === "enum" ? "info.mixedEnum" : "info.mixed")}</span
              >
            {/if}
            <span class="grow"></span>
            {#if ofFolders}
              <button
                class="deep"
                class:on={deep[f.key]}
                aria-pressed={!!deep[f.key]}
                title={t(f.ty.type === "enum" ? "info.deepMerge" : "info.deepReplace")}
                onclick={() => toggleDeep(f.key)}><Icon name="layers" size={11} />{t("info.deep")}</button
              >
            {/if}
            {#if !f.builtin}
              <button class="icon-btn sm x" title={t("info.deleteFieldTitle")} onclick={() => deleteField(f)}><Icon name="x" size={12} /></button>
            {/if}
          </div>
          {#if f.ty.type === "enum"}
            {#if values(f.key).length}
              <div class="chips">
                {#each values(f.key) as v (v)}
                  <span class="chip"
                    >{v}<button onclick={() => run(() => removeVal(f.key, v))} aria-label="remove"
                      ><Icon name="x" size={11} /></button
                    ></span
                  >
                {/each}
              </div>
            {/if}
            <Combobox
              placeholder={many ? t("info.addToAll") : t("info.add")}
              bind:value={() => tagInput[f.key] ?? "", (v) => (tagInput[f.key] = v)}
              suggest={(prefix, limit) => api.suggestValues(f.key, prefix, limit)}
              onpick={() => addTag(f.key)}
              onenter={() => addTag(f.key)}
            />
            {#if many && (tagInput[f.key] ?? "").trim()}
              <button class="btn sm ghost" onclick={() => run(() => removeVal(f.key, tagInput[f.key].trim()))}
                >{t("info.removeFromAll")}</button
              >
            {/if}
          {:else if f.ty.type === "toggle"}
            {@const on = single(f.key) === 1}
            <div class="toggles">
              <button
                class="fav"
                class:on
                aria-pressed={on}
                title={fieldName(f)}
                onclick={() => run(() => setVals(f.key, on ? [] : [1]))}><Icon name="heart" size={18} /></button
              >
              {#if many}
                <button class="btn sm ghost" onclick={() => run(() => setVals(f.key, []))}>{t("info.clearAll")}</button>
              {/if}
            </div>
          {:else if f.ty.type === "ranged_int"}
            {@const ty = f.ty}
            {@const cur = single(f.key) as number | undefined}
            {#if ty.max - ty.min <= 10}
              <div class="stars" role="radiogroup">
                {#each Array.from({ length: ty.max - ty.min }, (_, i) => ty.min + 1 + i) as n (n)}
                  <button
                    class="star"
                    role="radio"
                    aria-checked={cur !== undefined && Math.ceil(cur) === n}
                    title={String(n)}
                    onclick={(e) => {
                      const v = starValue(e, f.key, n);
                      run(() => setVals(f.key, cur === v ? [] : [v]));
                    }}><Star fill={cur === undefined ? 0 : cur - n + 1} /></button
                  >
                {/each}
              </div>
            {:else}
              <input class="input" type="number" min={ty.min} max={ty.max} value={cur ?? ""} placeholder={mixed(f.key) ? t("info.mixed") : ""} onchange={(e) => setScalar(f, e.currentTarget.value)} />
            {/if}
          {:else if f.ty.type === "text"}
            {#if f.key === "x.memo"}
              <textarea class="input" rows="3" value={(single(f.key) as string) ?? ""} placeholder={mixed(f.key) ? t("info.mixed") : ""} onchange={(e) => setScalar(f, e.currentTarget.value)}
              ></textarea>
            {:else}
              <input class="input" value={(single(f.key) as string) ?? ""} placeholder={mixed(f.key) ? t("info.mixed") : ""} onchange={(e) => setScalar(f, e.currentTarget.value)} />
            {/if}
          {:else}
            <input
              class="input"
              type="number"
              step={f.ty.type === "real" ? "any" : "1"}
              value={single(f.key) ?? ""}
              placeholder={mixed(f.key) ? t("info.mixed") : ""}
              onchange={(e) => setScalar(f, e.currentTarget.value)}
            />
          {/if}
        </div>
      {/each}

      {#if adding}
        <div class="new">
          <input class="input" placeholder={t("info.fieldName")} bind:value={newName} />
          <Select
            value={newType}
            options={Object.entries(typeLabels).map(([v, l]) => ({ value: v, label: t(l) }))}
            onchange={(v) => (newType = v as typeof newType)}
          />
          {#if newType === "ranged_int"}
            <div class="range">
              <label>{t("info.min")} <input class="input" type="number" bind:value={newMin} /></label>
              <label>{t("info.max")} <input class="input" type="number" bind:value={newMax} /></label>
            </div>
          {/if}
          <div class="row">
            <button class="btn sm ghost" onclick={() => (adding = false)}>{t("common.cancel")}</button>
            <button class="btn sm primary" onclick={createField}>{t("common.add")}</button>
          </div>
        </div>
      {:else}
        <button class="btn sm ghost add" onclick={() => (adding = true)}><Icon name="plus" size={13} />{t("info.addField")}</button>
      {/if}
    </section>
  {/if}
  {#if notice}<p class="notice">{notice}</p>{/if}
  {#if error}<p class="error">{error}</p>{/if}
</div>

<style>
  .mixed {
    margin-left: 6px;
    padding: 0 7px;
    border-radius: var(--radius-pill);
    background: var(--surface-2);
    color: var(--muted);
    font-size: 11px;
    font-weight: 400;
    text-transform: none;
    letter-spacing: 0;
  }
  .info {
    height: 100%;
    overflow-y: auto;
    padding: 14px 14px 20px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .title {
    margin: 0 0 8px;
    font-size: 13px;
    font-weight: 600;
    word-break: break-all;
    user-select: text;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 5px 14px;
    margin: 0;
    font-size: 12px;
  }
  dt {
    color: var(--faint);
  }
  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--fg-2);
    user-select: text;
  }
  /* minmax(0, 1fr): auto tracks would grow to an input's intrinsic width on narrow panels. */
  .fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
  }
  .field {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }
  .label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 18px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 500;
  }
  .title :global(svg) {
    vertical-align: -2px;
    color: var(--accent);
  }
  .hint {
    margin-top: 8px;
    line-height: 1.5;
  }
  .grow {
    flex: 1;
  }
  /* Per field: folder edits also apply to everything inside. */
  .deep {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 18px;
    padding: 0 7px;
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: transparent;
    color: var(--faint);
    font-size: 11px;
    white-space: nowrap;
  }
  .deep.on {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
  }
  .notice {
    color: var(--accent);
    margin: 0;
    font-size: 12px;
  }
  .x {
    opacity: 0;
  }
  .field:hover .x {
    opacity: 1;
  }
  @media (hover: none) {
    .x {
      opacity: 1;
    }
  }
  .input {
    width: 100%;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  /* Long tag values wrap inside the chip. */
  .chip {
    padding-right: 4px;
    max-width: 100%;
    height: auto;
    min-height: 24px;
    overflow-wrap: anywhere;
  }
  .chip button {
    flex-shrink: 0;
  }
  .chip button {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--faint);
  }
  .chip button:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .stars {
    display: flex;
    gap: 2px;
  }
  .toggles {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .fav {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--faint);
  }
  .fav:hover {
    background: var(--hover);
  }
  .fav.on {
    color: #ff4d6d;
  }
  .fav.on :global(path) {
    fill: currentColor;
  }
  .star {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--faint);
  }
  .star:hover {
    background: var(--hover);
  }
  .new {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }
  .range {
    display: flex;
    gap: 6px;
  }
  .range label {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
    font-size: 12px;
  }
  .row {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }
  .add {
    justify-self: start;
  }
  .muted {
    color: var(--muted);
  }
  .center {
    text-align: center;
    margin-top: 40px;
  }
  .small {
    font-size: 12px;
    margin: 0;
  }
  .error {
    color: var(--danger);
    margin: 0;
    font-size: 12px;
    overflow-wrap: anywhere;
  }
</style>
