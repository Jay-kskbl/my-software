// 待办页（plan §3.10.3、§5.4）：矮天空带 → 新增框 → 分组「已逾期 / 今天 / 之后」→ 折叠的「已完成」（本月）。
// 待办页不被夜幕覆盖；私密项未解锁时只显示占位行，点击去解锁（与往日共用一把锁）。
// 本轮实现：新增（含优先级 / 私密）、勾选 + 6 秒撤销、行内改字、删除 + 撤销、已完成区。
// 到期 / 提醒 / 重复选择器、子任务、拖动排序在 M2 / M3.5 按原型补齐（后端命令已就绪）。
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errorText } from "../../lib/ipc";
import { dueLabel, priorityMark, startLabel } from "../../lib/format";
import { isComposing } from "../../lib/ime";
import { useTicker } from "../../lib/hooks";
import type { Priority, TodoDto, TodoOverview } from "../../lib/types";

interface Props {
  focusId: string | null;
  unlocked: boolean;
  onNeedUnlock: () => void;
}

type Toast = { kind: "done" | "deleted"; id: string; text: string; key: number };

const GROUPS: { key: "overdue" | "today" | "later"; label: string }[] = [
  { key: "overdue", label: "已逾期" },
  { key: "today", label: "今天" },
  { key: "later", label: "之后" },
];

export function TodoPage({ focusId, unlocked, onNeedUnlock }: Props) {
  const [ov, setOv] = useState<TodoOverview | null>(null);
  const [done, setDone] = useState<TodoDto[] | null>(null);
  const [text, setText] = useState("");
  const [more, setMore] = useState(false);
  const [priority, setPriority] = useState<Priority>("normal");
  const [isPrivate, setIsPrivate] = useState(false);
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  const skipBlurSave = useRef(false);
  const [toast, setToast] = useState<Toast | null>(null);
  const [error, setError] = useState<string | null>(null);
  const tick = useTicker(30_000);

  const refresh = useCallback(() => {
    api
      .todoOverview()
      .then(setOv)
      .catch((e) => setError(errorText(e)));
  }, []);

  useEffect(refresh, [refresh, tick, unlocked]);

  useEffect(() => {
    if (!focusId) return;
    document.getElementById(`todo-${focusId}`)?.scrollIntoView({ block: "center" });
  }, [focusId, ov]);

  // 已完成区按月懒加载（D10），默认只取本月
  const fetchDone = async () => {
    const now = new Date();
    try {
      setDone(await api.todoDoneMonth(now.getFullYear(), now.getMonth() + 1));
    } catch (e) {
      setError(errorText(e));
    }
  };
  const toggleDone = () => (done ? setDone(null) : void fetchDone());

  const add = async () => {
    const t = text.trim();
    if (!t) return;
    try {
      await api.todoCreate({ text: t, priority, is_private: isPrivate });
      setText("");
      setPriority("normal");
      setIsPrivate(false);
      setError(null);
      refresh();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const showToast = (kind: Toast["kind"], t: TodoDto) => {
    const key = Date.now();
    setToast({ kind, id: t.id, text: t.text ?? "", key });
    window.setTimeout(() => setToast((x) => (x && x.key === key ? null : x)), 6000);
  };

  const check = async (t: TodoDto) => {
    try {
      const r = await api.todoToggle(t.id, true);
      if (r.done) showToast("done", t);
      refresh();
      if (done) void fetchDone();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const reopen = async (t: TodoDto) => {
    try {
      const r = await api.todoToggle(t.id, false);
      if (r.kept_successor) setError("已有后续一条，这次只重新打开了本条");
      refresh();
      setDone((list) => list?.filter((x) => x.id !== t.id) ?? null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const remove = async (t: TodoDto) => {
    try {
      await api.todoDelete(t.id);
      showToast("deleted", t);
      refresh();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const undoToast = async () => {
    if (!toast) return;
    try {
      if (toast.kind === "done") await api.todoUndoComplete(toast.id);
      else await api.todoRestore(toast.id);
      setToast(null);
      refresh();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const saveEdit = async () => {
    if (!editing) return;
    try {
      await api.todoUpdateText(editing.id, editing.text);
      setEditing(null);
      refresh();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const total = ov ? ov.overdue.length + ov.today.length + ov.later.length : 0;

  return (
    <div className="flex min-h-full flex-col">
      <header
        className="flex h-[112px] shrink-0 items-end gap-3 px-10 pb-5"
        style={{ background: "linear-gradient(180deg, var(--sky-0), var(--sky-1) 60%, var(--sky-2))" }}
      >
        <h1 className="font-disp text-3xl font-light text-[#F1ECDD]">待办</h1>
        <span className="chip border-white/30 bg-black/25 text-[#F1ECDD]">免密开放</span>
        <span className="chip tabular border-white/30 bg-black/25 text-[#F1ECDD]">未完成 {total}</span>
      </header>

      <div className="mx-auto flex w-full max-w-[760px] flex-col gap-5 px-6 py-6">
        <div className="card p-3">
          <div className="flex gap-2">
            <input
              className="field"
              placeholder="想到什么，先记在这里（Enter 添加）"
              maxLength={200}
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !isComposing(e)) {
                  e.preventDefault();
                  void add();
                }
              }}
            />
            <button className="btn-ghost shrink-0" aria-expanded={more} onClick={() => setMore(!more)}>
              更多
            </button>
          </div>
          {more && (
            <div className="mt-3 flex flex-wrap items-center gap-4 text-sm text-ink-2">
              <span className="flex items-center gap-1">
                优先级
                {(["high", "normal", "low"] as const).map((p) => (
                  <button key={p} className={priority === p ? "btn" : "btn-ghost"} onClick={() => setPriority(p)}>
                    {p === "high" ? "高" : p === "low" ? "低" : "普通"}
                  </button>
                ))}
              </span>
              <label className="flex items-center gap-1">
                <input type="checkbox" checked={isPrivate} onChange={(e) => setIsPrivate(e.target.checked)} />
                私密（免口令界面只显示占位）
              </label>
            </div>
          )}
        </div>

        {error && (
          <p className="text-sm text-rose" role="alert">
            {error}
          </p>
        )}

        {ov && total === 0 && <p className="py-8 text-center text-ink-3">还没有要做的事 · 想到什么，先记在这里</p>}

        {ov &&
          GROUPS.map(({ key, label }) => {
            const items = ov[key];
            if (items.length === 0) return null;
            return (
              <section key={key} aria-label={label}>
                <h2 className="text-label mb-2 text-ink-3">
                  {label} <span className="tabular">{items.length}</span>
                </h2>
                <ul className="card divide-y divide-[var(--line)]">
                  {items.map((t) =>
                    t.decrypt_failed ? (
                      <li key={t.id} id={`todo-${t.id}`} className="flex items-center gap-3 px-4 py-3 text-sm text-rose" role="alert">
                        解密失败（密钥不符或数据被改动）
                      </li>
                    ) : t.locked ? (
                      <li key={t.id} id={`todo-${t.id}`}>
                        <button className="flex w-full items-center gap-3 px-4 py-3 text-left text-ink-3" onClick={onNeedUnlock}>
                          <span aria-hidden>☾</span> 一条私密待办 · 解锁后可见
                        </button>
                      </li>
                    ) : (
                      <li key={t.id} id={`todo-${t.id}`} className={`group flex items-center gap-3 px-4 py-3 ${focusId === t.id ? "bg-accent-soft" : ""}`}>
                        <button
                          aria-label="完成"
                          className="h-[18px] w-[18px] shrink-0 rounded-full border-[1.5px] border-ink-3 hover:border-accent"
                          onClick={() => void check(t)}
                        />
                        {editing?.id === t.id ? (
                          <input
                            className="field flex-1"
                            autoFocus
                            maxLength={200}
                            value={editing.text}
                            onChange={(e) => setEditing({ id: t.id, text: e.target.value })}
                            onBlur={() => {
                              if (skipBlurSave.current) {
                                skipBlurSave.current = false;
                                return;
                              }
                              void saveEdit();
                            }}
                            onKeyDown={(e) => {
                              if (e.key === "Enter" && !isComposing(e)) {
                                e.preventDefault();
                                skipBlurSave.current = true;
                                void saveEdit();
                              } else if (e.key === "Escape") {
                                e.preventDefault();
                                skipBlurSave.current = true;
                                setEditing(null);
                              }
                            }}
                          />
                        ) : (
                          <button
                            className="min-w-0 flex-1 truncate text-left"
                            onClick={() => {
                              skipBlurSave.current = false;
                              setEditing({ id: t.id, text: t.text ?? "" });
                            }}
                          >
                            {t.text}
                          </button>
                        )}
                        <span className="flex shrink-0 items-center gap-2 text-xs text-ink-3">
                          {priorityMark(t) && (
                            <span className={`rounded px-1 ${t.priority === "high" ? "bg-rose-soft text-rose" : "bg-card-3"}`}>{priorityMark(t)}</span>
                          )}
                          {t.is_private && <span title="私密">☾</span>}
                          {t.due && <span>{dueLabel(t.due)}</span>}
                          {t.overdue_days ? <span className="text-rose">已逾期 {t.overdue_days} 天</span> : null}
                          {t.subtasks_total > 0 && (
                            <span className="tabular">
                              {t.subtasks_done}/{t.subtasks_total}
                            </span>
                          )}
                          <span>{startLabel(t)}</span>
                        </span>
                        <button className="btn-ghost text-xs text-rose opacity-0 group-hover:opacity-100 focus:opacity-100" onClick={() => void remove(t)}>
                          删除
                        </button>
                      </li>
                    ),
                  )}
                </ul>
              </section>
            );
          })}

        {ov && ov.overdue.length + ov.today.length === 0 && total > 0 && <p className="text-center text-ink-3">眼下的事都做完了</p>}

        <section>
          <button className="btn-ghost" aria-expanded={!!done} onClick={toggleDone}>
            已完成（本月）{done ? "▴" : "▾"}
          </button>
          {done && (
            <ul className="card mt-2 divide-y divide-[var(--line)]">
              {done.length === 0 && <li className="fine px-4 py-3">本月还没有完成的事</li>}
              {done.map((t) => (
                <li key={t.id} className="flex items-center gap-3 px-4 py-3">
                  {t.decrypt_failed ? (
                    <span className="text-sm text-rose" role="alert">
                      解密失败（密钥不符或数据被改动）
                    </span>
                  ) : t.locked ? (
                    <span className="text-ink-3">☾ 一条私密待办 · 解锁后可见</span>
                  ) : (
                    <>
                      <button
                        aria-label="重新打开"
                        className="flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-full bg-accent text-[10px] text-accent-ink"
                        onClick={() => void reopen(t)}
                      >
                        ✦
                      </button>
                      <span className="min-w-0 flex-1 truncate text-ink-2 line-through">{t.text}</span>
                    </>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>

      {toast && (
        <div key={toast.key} role="status" className="card anim-enter fixed bottom-8 left-1/2 flex -translate-x-1/2 items-center gap-3 overflow-hidden px-4 py-2">
          {toast.kind === "done" ? "已完成" : "已移入回收站"}
          <button className="btn-ghost text-accent" onClick={() => void undoToast()}>
            撤销
          </button>
          <span className="anim-drain absolute bottom-0 left-0 h-0.5 bg-accent" />
        </div>
      )}
    </div>
  );
}
