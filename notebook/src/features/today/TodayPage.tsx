// 「今日」页（plan §5.4）：天空带（日期、星期、状态胶囊）+ 纸面（时间线 + 右侧栏）+ 撰写区。
// 一天是一页纸：左时间、中「星茎」串起当天每条；正文楷体 17 / 1.95。文字永远落在不透明纸面上。
// 删除可撤销（6 秒）；距封存倒计时；跨零点延后、时钟回拨 / 跳变、提醒暂停的提示条。
// 「草生长」「草化星」动画与静态 SVG 场景在 M2 按原型补齐。
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { api, errorText, onEffect } from "../../lib/ipc";
import { countdown, hhmm, monthDay, weekday } from "../../lib/format";
import { isComposerSubmit } from "../../lib/ime";
import { useDebounced, useTauriEvent, useTicker } from "../../lib/hooks";
import type { Entry, OpenDayInfo } from "../../lib/types";

interface Undo {
  id: string;
  key: number;
}

export function TodayPage() {
  const [info, setInfo] = useState<OpenDayInfo | null>(null);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [trash, setTrash] = useState<Entry[] | null>(null);
  const [draft, setDraft] = useState("");
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  const [undo, setUndo] = useState<Undo | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const tick = useTicker(30_000);

  const [saveDraft, , cancelDraft] = useDebounced<string>((v) => {
    api.draftSave(v).catch(() => undefined);
  }, 400);

  const refresh = useCallback(async () => {
    try {
      const [i, list] = await Promise.all([api.openDayInfo(), api.todayList()]);
      setInfo(i);
      setEntries(list);
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
    api
      .draftLoad()
      .then((d) => d && setDraft(d.text))
      .catch(() => undefined);
  }, [refresh]);

  useEffect(() => {
    api.openDayInfo().then(setInfo).catch(() => undefined);
  }, [tick]);

  useTauriEvent(
    () =>
      onEffect((e) => {
        if (e.type === "day_sealed") {
          setNotice(`昨天的 ${e.sealed_entries} 条已化作星光，收进「往日」`);
          setTrash(null);
          void refresh();
        } else if (e.type === "seal_deferred" || e.type === "clock_jump" || e.type === "clock_behind") {
          api.openDayInfo().then(setInfo).catch(() => undefined);
        }
      }),
    [refresh],
  );

  const submit = async () => {
    const t = draft.trim();
    if (!t) return;
    cancelDraft(); // 后端在同一事务里清草稿
    try {
      const e = await api.todayCreate(t, true);
      setDraft("");
      setEntries((list) => [...list, e]);
      setError(null);
      void refresh();
    } catch (err) {
      saveDraft(draft);
      setError(errorText(err));
    }
  };

  const saveEdit = async () => {
    if (!editing) return;
    try {
      const e = await api.todayUpdate(editing.id, editing.text);
      setEntries((list) => list.map((x) => (x.id === e.id ? e : x)));
      setEditing(null);
    } catch (err) {
      setError(errorText(err));
    }
  };

  const remove = async (id: string) => {
    try {
      await api.todayDelete(id);
      setEntries((list) => list.filter((x) => x.id !== id));
      setUndo({ id, key: Date.now() });
      window.setTimeout(() => setUndo((u) => (u && u.id === id ? null : u)), 6000);
      if (trash) setTrash(await api.todayTrash());
    } catch (err) {
      setError(errorText(err));
    }
  };

  const restore = async (id: string) => {
    try {
      await api.todayRestore(id);
      setUndo(null);
      if (trash) setTrash(await api.todayTrash());
      void refresh();
    } catch (err) {
      setError(errorText(err));
    }
  };

  if (!info) return error ? <p className="p-10 text-rose">{error}</p> : null;

  return (
    <div className="flex min-h-full flex-col">
      {/* 天空带：暮色渐变是背景，日期落在其上的大字不承载正文 */}
      <header
        className="relative h-[172px] shrink-0 px-10 pt-8"
        style={{
          background:
            "linear-gradient(180deg, var(--sky-0), var(--sky-1) 30%, var(--sky-2) 55%, var(--sky-3) 75%, var(--sky-4) 92%, var(--sky-5))",
        }}
      >
        <div className="flex items-end gap-4">
          <span className="text-date text-[#F1ECDD]">{monthDay(info.open_day)}</span>
          <span className="pb-1 text-[#E6E2D6]">{weekday(info.open_day)}</span>
        </div>
        <div className="mt-4 flex gap-2">
          <span className="chip border-white/30 bg-black/25 text-[#F1ECDD]">今日 · 免密开放</span>
          <span className="chip tabular border-white/30 bg-black/25 text-[#F1ECDD]">
            {info.today_count} 条 · {info.today_chars} 字
          </span>
        </div>
      </header>

      {/* 提示条 */}
      <div className="flex flex-col gap-2 px-10 pt-4">
        {notice && (
          <Banner onClose={() => setNotice(null)}>
            <span className="text-star-3">✦</span> {notice}
          </Banner>
        )}
        {info.deferred && (
          <Banner>
            子夜已过 · 这条仍记到 {monthDay(info.open_day)}
            <button className="btn-ghost ml-2" onClick={() => void api.forceAdvance().then(refresh)}>
              改记到 {monthDay(info.logical_today)}
            </button>
          </Banner>
        )}
        {info.clock_check_pending && (
          <Banner>
            系统时间发生跳变，今日区暂按 {monthDay(info.open_day)} 保护。
            <button className="btn-ghost ml-2" onClick={() => void api.confirmClock().then(refresh)}>
              时间没问题，继续
            </button>
          </Banner>
        )}
        {info.rollover_waiting && (
          <Banner>
            日界线已调整为 {String(info.rollover_hour).padStart(2, "0")}:00，今日区暂保持 {monthDay(info.open_day)}，
            {String(info.rollover_hour).padStart(2, "0")}:00 后自动恢复正常。
          </Banner>
        )}
        {!info.rollover_waiting && info.clock_behind_days > 0 && (
          <Banner>系统时间早于上次记录（{monthDay(info.open_day)}），今日区已按上次日期保护。</Banner>
        )}
        {info.reminder_level === 2 && (
          <Banner>
            提醒已暂停（连续 6 天未响应）
            <button className="btn-ghost ml-2" onClick={() => void api.resumeReminders().then(refresh)}>
              恢复
            </button>
          </Banner>
        )}
        {error && <p className="text-sm text-rose">{error}</p>}
      </div>

      <div className="flex flex-1 gap-6 px-10 py-6">
        {/* 纸面：时间线 */}
        <section className="card min-w-0 flex-1 p-6" aria-label="今天的记录">
          {/* 跨零点编辑保护（§5.14 #11）：若心跳先完成了封存，仍保留未保存的编辑内容，绝不丢字 */}
          {editing && !entries.some((x) => x.id === editing.id) && (
            <div className="mb-5 flex flex-col gap-2 rounded-[10px] border border-line bg-bg-0 p-4">
              <p className="text-xs text-ink-2">这条记录已随日界线封存，未保存的修改已保留在下方：</p>
              <textarea
                className="field text-body min-h-[96px]"
                lang="zh-CN"
                spellCheck={false}
                value={editing.text}
                onChange={(ev) => setEditing({ id: editing.id, text: ev.target.value })}
                onKeyDown={(ev) => {
                  if (isComposerSubmit(ev)) {
                    ev.preventDefault();
                    void saveEdit();
                  } else if (ev.key === "Escape") setEditing(null);
                }}
              />
              <div className="flex flex-wrap gap-2">
                <button className="btn-primary" onClick={() => void saveEdit()}>
                  保存
                </button>
                <button
                  className="btn"
                  disabled={!editing.text.trim()}
                  onClick={() => {
                    const t = editing.text.trim();
                    if (!t) return;
                    void api
                      .todayCreate(t, false)
                      .then(() => {
                        setEditing(null);
                        setError(null);
                        void refresh();
                      })
                      .catch((err) => setError(errorText(err)));
                  }}
                >
                  改记到今日
                </button>
                <button className="btn-ghost" onClick={() => setEditing(null)}>
                  放弃
                </button>
              </div>
            </div>
          )}
          {entries.length === 0 ? (
            <p className="py-10 text-center text-ink-3">天苍苍，野茫茫 · 今天的草地还空着</p>
          ) : (
            <ol className="relative flex flex-col gap-5">
              {entries.map((e) => (
                <li key={e.id} className="group anim-enter grid grid-cols-[48px_16px_1fr] gap-3">
                  <time className="fine tabular pt-1.5 text-right">{hhmm(e.created_at)}</time>
                  <span className="relative flex justify-center pt-2.5" aria-hidden>
                    <span className="h-2 w-2 rounded-full bg-accent" />
                    <span className="absolute top-5 h-[calc(100%+4px)] w-px bg-line-2" />
                  </span>
                  {e.decrypt_failed ? (
                    <div className="min-w-0">
                      <p className="pt-1 text-sm text-rose" role="alert">
                        解密失败（密钥不符或数据被改动）
                      </p>
                    </div>
                  ) : editing?.id === e.id ? (
                    <div className="flex flex-col gap-2">
                      <textarea
                        className="field text-body min-h-[96px]"
                        lang="zh-CN"
                        spellCheck={false}
                        value={editing.text}
                        onChange={(ev) => setEditing({ id: e.id, text: ev.target.value })}
                        onKeyDown={(ev) => {
                          if (isComposerSubmit(ev)) {
                            ev.preventDefault();
                            void saveEdit();
                          } else if (ev.key === "Escape") setEditing(null);
                        }}
                      />
                      <div className="flex gap-2">
                        <button className="btn-primary" onClick={() => void saveEdit()}>
                          保存
                        </button>
                        <button className="btn-ghost" onClick={() => setEditing(null)}>
                          取消
                        </button>
                      </div>
                    </div>
                  ) : (
                    <div className="min-w-0">
                      <p className="text-body whitespace-pre-wrap break-words" lang="zh-CN">
                        {e.text}
                      </p>
                      <div className="mt-1 flex gap-1 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
                        <button className="btn-ghost text-xs" onClick={() => setEditing({ id: e.id, text: e.text })}>
                          编辑
                        </button>
                        <button className="btn-ghost text-xs text-rose" onClick={() => void remove(e.id)}>
                          删除
                        </button>
                      </div>
                    </div>
                  )}
                </li>
              ))}
            </ol>
          )}
        </section>

        {/* 右侧栏 232 px */}
        <aside className="flex w-[232px] shrink-0 flex-col gap-4">
          <div className="card p-4">
            <p className="text-label text-ink-3">距封存</p>
            <p className="mt-1 text-lg tabular">{countdown(info.seal_at_ms)}</p>
            <p className="fine mt-1">
              新的一天从 {String(info.rollover_hour).padStart(2, "0")}:00 开始，之后今天的记录收进「往日」。
            </p>
          </div>
          <div className="card p-4">
            <p className="text-label text-ink-3">往年今日</p>
            <p className="fine mt-1">解锁往日后可见（解锁前不显示条数与内容）。</p>
          </div>
          <div className="card p-4">
            <button className="btn-ghost w-full justify-between" onClick={() => void api.todayTrash().then((t) => setTrash(trash ? null : t))}>
              最近删除 <span>{trash ? "▴" : "▾"}</span>
            </button>
            {trash && (
              <ul className="mt-2 flex flex-col gap-2">
                {trash.length === 0 && <li className="fine">今天没有删除过</li>}
                {trash.map((t) => (
                  <li key={t.id} className="flex items-center gap-2 text-sm">
                    <span className={`min-w-0 flex-1 truncate ${t.decrypt_failed ? "text-rose" : "text-ink-2"}`}>
                      {t.decrypt_failed ? "解密失败（密钥不符或数据被改动）" : t.text}
                    </span>
                    <button className="btn-ghost text-xs" onClick={() => void restore(t.id)}>
                      恢复
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </aside>
      </div>

      {/* 撰写区（草带）：Ctrl+Enter 记下，Enter 换行 */}
      <footer className="sticky bottom-0 border-t border-line px-10 py-4" style={{ background: "linear-gradient(180deg, var(--g-back), var(--g-front))" }}>
        <div className="card flex items-end gap-3 p-3">
          <textarea
            className="text-body min-h-[52px] flex-1 resize-y bg-transparent outline-none placeholder:text-ink-3"
            lang="zh-CN"
            spellCheck={false}
            placeholder="写下此刻……（Ctrl + Enter 记下）"
            value={draft}
            onChange={(e) => {
              setDraft(e.target.value);
              saveDraft(e.target.value);
            }}
            onKeyDown={(e) => {
              if (isComposerSubmit(e)) {
                e.preventDefault();
                void submit();
              }
            }}
          />
          <button className="btn-primary" disabled={!draft.trim()} onClick={() => void submit()}>
            记下
          </button>
        </div>
      </footer>

      {undo && (
        <div key={undo.key} role="status" className="card anim-enter fixed bottom-24 left-1/2 flex -translate-x-1/2 items-center gap-3 overflow-hidden px-4 py-2">
          已移入回收站
          <button className="btn-ghost text-accent" onClick={() => void restore(undo.id)}>
            撤销
          </button>
          <span className="anim-drain absolute bottom-0 left-0 h-0.5 bg-accent" />
        </div>
      )}
    </div>
  );
}

function Banner({ children, onClose }: { children: ReactNode; onClose?: () => void }) {
  return (
    <div className="card anim-enter flex items-center gap-2 px-4 py-2 text-sm text-ink-2">
      <span className="flex-1">{children}</span>
      {onClose && (
        <button className="btn-ghost text-xs" aria-label="知道了" onClick={onClose}>
          知道了
        </button>
      )}
    </div>
  );
}
