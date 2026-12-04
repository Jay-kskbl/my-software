// 悬浮输入条（plan §3.2、§3.10.7、§5.4）：
//  ┌ 抽屉：最近 5 条今日记录（在待办条之上展开，最大 340 px）
//  ├ 待办条：只显示一条「下一件事」，露珠勾选 → 「已完成 · 撤销」1.2 秒后换下一条；「›」本次呼出期间轮换
//  └ 输入条：左徽标（拖动 / 双击打开主窗口）· 自动增高的输入区 · 「今日 N ▾」· 发送钮
// 只用 quick 窗口允许的命令；待办条在窗口显示之后异步加载，不拖慢「热键 → 可输入」。
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, EV_QUICK_SHOWN, errorText, onEffect, onEvent } from "../../lib/ipc";
import { isQuickSubmit } from "../../lib/ime";
import { hhmm, monthDay, startLabel } from "../../lib/format";
import { useDebounced, useTauriEvent, useTicker } from "../../lib/hooks";
import type { Entry, OpenDayInfo, TodoFocus } from "../../lib/types";

const MAX_INPUT_H = 190; // 约 6 行
const MARGIN = 8;
const BAR_MIN_H = 56;

export function QuickBar() {
  const [text, setText] = useState("");
  const [dayInfo, setDayInfo] = useState<OpenDayInfo | null>(null);
  const [focus, setFocus] = useState<TodoFocus | null>(null);
  const [skip, setSkip] = useState(0);
  const [justDone, setJustDone] = useState<{ id: string; text: string } | null>(null);
  const [drawer, setDrawer] = useState<Entry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const doneTimer = useRef<number | null>(null);
  const tick = useTicker(15_000);

  const count = dayInfo?.today_count ?? 0;

  const [saveDraft, flushDraft, cancelDraft] = useDebounced<string>((v) => {
    api.draftSave(v).catch(() => undefined);
  }, 400);

  const refreshInfo = useCallback(() => {
    api.openDayInfo().then(setDayInfo).catch(() => undefined);
  }, []);

  const refreshFocus = useCallback((s: number) => {
    api
      .todoFocus(s)
      .then(setFocus)
      .catch(() => setFocus(null));
  }, []);

  // 首次加载：恢复草稿（强杀 / 断电后也在）
  useEffect(() => {
    api
      .draftLoad()
      .then((d) => d && setText(d.text))
      .catch(() => undefined);
    refreshInfo();
    refreshFocus(0);
  }, [refreshInfo, refreshFocus]);

  useEffect(() => {
    refreshInfo();
  }, [tick, refreshInfo]);

  // 每次呼出：聚焦输入框，重新取「下一件事」（换一条的游标只在本次呼出期间有效）
  useTauriEvent(
    () =>
      onEvent(EV_QUICK_SHOWN, () => {
        inputRef.current?.focus();
        setSkip(0);
        setDrawer(null);
        refreshInfo();
        refreshFocus(0);
      }),
    [refreshInfo, refreshFocus],
  );

  // 子夜封存与延后封存状态刷新
  useTauriEvent(
    () =>
      onEffect((e) => {
        if (e.type === "day_sealed") {
          setDrawer(null);
          refreshInfo();
        } else if (e.type === "seal_deferred" || e.type === "clock_jump" || e.type === "clock_behind") {
          refreshInfo();
        }
      }),
    [refreshInfo],
  );

  // 输入区自动增高（最多 6 行）
  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, MAX_INPUT_H)}px`;
  }, [text]);

  // 窗口高度跟随内容，向上生长、底边不动
  useLayoutEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const h = Math.ceil(el.getBoundingClientRect().height) + MARGIN * 2;
    api.quickResize(Math.max(h, BAR_MIN_H + MARGIN * 2)).catch(() => undefined);
  }, [text, focus, justDone, drawer, error, dayInfo?.deferred]);

  const submit = async () => {
    const t = text.trim();
    if (!t) return;
    cancelDraft(); // 后端在同一事务里清草稿
    try {
      await api.todayCreate(t, true);
      setText("");
      setError(null);
      refreshInfo();
      if (drawer) setDrawer(await api.todayList().then((l) => l.slice(-5)));
    } catch (e) {
      // 写入失败时文字原样保留（日记不能丢字），草稿重新落盘
      saveDraft(text);
      setError(errorText(e));
    }
  };

  const hide = async () => {
    flushDraft();
    await api.quickHide().catch(() => undefined);
  };

  const onKeyDown = (e: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (isQuickSubmit(e)) {
      e.preventDefault();
      void submit();
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (drawer) setDrawer(null);
      else void hide();
    }
  };

  const toggleDrawer = async () => {
    if (drawer) return setDrawer(null);
    try {
      const list = await api.todayList();
      setDrawer(list.slice(-5));
    } catch (e) {
      setError(errorText(e));
    }
  };

  const check = async () => {
    if (!focus) return;
    const { id, text: t } = focus.item;
    try {
      await api.todoToggle(id, true);
      setJustDone({ id, text: t ?? "" });
      if (doneTimer.current) window.clearTimeout(doneTimer.current);
      doneTimer.current = window.setTimeout(() => {
        setJustDone(null);
        refreshFocus(skip);
      }, 1200);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const undo = async () => {
    if (!justDone) return;
    if (doneTimer.current) window.clearTimeout(doneTimer.current);
    await api.todoUndoComplete(justDone.id).catch((e) => setError(errorText(e)));
    setJustDone(null);
    refreshFocus(skip);
  };

  const next = () => {
    const s = skip + 1;
    setSkip(s);
    refreshFocus(s);
  };

  return (
    <div className="flex h-screen flex-col justify-end p-2">
      <div ref={rootRef} className="flex flex-col gap-2">
        {drawer && (
          <div className="card anim-enter max-h-[340px] overflow-auto p-3">
            {drawer.length === 0 ? (
              <p className="fine">天苍苍，野茫茫 · 今天的草地还空着</p>
            ) : (
              <ul className="flex flex-col gap-2">
                {drawer.map((e) => (
                  <li key={e.id} className="flex gap-3">
                    <span className="fine tabular w-10 shrink-0 pt-0.5">{hhmm(e.created_at)}</span>
                    {e.decrypt_failed ? (
                      <span className="text-xs text-rose" role="alert">
                        解密失败（密钥不符或数据被改动）
                      </span>
                    ) : (
                      <span className="line-clamp-2 text-[15px] leading-[26px]" style={{ fontFamily: "var(--font-body)" }}>
                        {e.text}
                      </span>
                    )}
                  </li>
                ))}
              </ul>
            )}
            <button className="btn-ghost mt-2 text-xs" onClick={() => void api.openMain("today")}>
              已自动保存 · 打开完整日记 ↗
            </button>
          </div>
        )}

        {(focus || justDone) && (
          <div
            className="flex h-10 items-center gap-2 rounded-[20px] border border-line bg-card px-3 shadow-card"
            style={{ opacity: 0.96 }}
          >
            {justDone ? (
              <>
                <span className="text-sm text-ink-2 line-through">{justDone.text}</span>
                <span className="fine ml-auto">已完成 ·</span>
                <button className="btn-ghost text-xs" onClick={() => void undo()}>
                  撤销
                </button>
              </>
            ) : (
              focus && (
                <>
                  <button
                    aria-label="完成这件事"
                    className="h-[18px] w-[18px] shrink-0 rounded-full border-[1.5px] border-ink-3 hover:border-accent"
                    onClick={() => void check()}
                  />
                  <button
                    className="min-w-0 flex-1 truncate text-left text-sm"
                    title="在待办页打开"
                    onClick={() => void api.openMain(`todos/${focus.item.id}`)}
                  >
                    {focus.item.text}
                  </button>
                  <span className="fine shrink-0">{startLabel(focus.item)}</span>
                  {focus.total > 1 && (
                    <button aria-label="换一条" className="btn-ghost px-1" onClick={next}>
                      ›
                    </button>
                  )}
                </>
              )
            )}
          </div>
        )}

        {dayInfo?.deferred && (
          <div className="flex items-center gap-2 rounded-[12px] border border-line bg-card px-3 py-1.5 text-xs text-ink-2 shadow-card">
            <span className="flex-1">子夜已过 · 这条仍记到 {monthDay(dayInfo.open_day)}</span>
            <button
              className="btn-ghost shrink-0 text-xs text-accent"
              onClick={() => void api.forceAdvance().then(refreshInfo).catch((e) => setError(errorText(e)))}
            >
              改记到 {monthDay(dayInfo.logical_today)}
            </button>
          </div>
        )}

        {error && <p className="rounded-[10px] bg-rose-soft px-3 py-1 text-xs text-rose">{error}</p>}

        <div
          className="flex items-end gap-2 border border-line bg-card px-2 py-2 shadow-card"
          style={{ borderRadius: text.includes("\n") || text.length > 24 ? 22 : 28, opacity: 0.92 }}
        >
          <div
            title="拖动移动 · 双击打开日记"
            className="flex h-10 w-10 shrink-0 cursor-move items-center justify-center"
            onMouseDown={(e) => {
              // 拖动与双击分开处理：不用 data-tauri-drag-region（它在双击时会尝试最大化窗口）
              if (e.button !== 0) return;
              e.preventDefault();
              if (e.detail >= 2) void api.openMain("today");
              else void getCurrentWindow().startDragging();
            }}
          >
            <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden>
              <path d="M14.5 3.5a7.5 7.5 0 1 0 6 11.8A6.2 6.2 0 0 1 14.5 3.5z" fill="var(--logo-moon)" />
              <path d="M12 21c0-3 .5-5 2-7M12 21c0-2.4-.8-4-2.4-5.4M12 21c.3-1.8 1.4-3 3.2-3.8" stroke="var(--logo-grass)" strokeWidth="1.6" fill="none" strokeLinecap="round" />
            </svg>
          </div>
          <textarea
            ref={inputRef}
            autoFocus
            rows={1}
            spellCheck={false}
            autoComplete="off"
            lang="zh-CN"
            value={text}
            placeholder="此刻在想什么……"
            className="max-h-[190px] min-h-[40px] flex-1 resize-none bg-transparent py-2 text-[15px] leading-[26px] text-ink-1 outline-none placeholder:text-ink-3"
            style={{ fontFamily: "var(--font-body)" }}
            onChange={(e) => {
              setText(e.target.value);
              saveDraft(e.target.value);
            }}
            onKeyDown={onKeyDown}
          />
          <button className="btn-ghost h-10 shrink-0 text-xs tabular" onClick={() => void toggleDrawer()}>
            今日 {count} {drawer ? "▴" : "▾"}
          </button>
          <button
            aria-label="记下"
            disabled={!text.trim()}
            className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-accent text-accent-ink"
            onClick={() => void submit()}
          >
            ↑
          </button>
        </div>
      </div>
    </div>
  );
}
