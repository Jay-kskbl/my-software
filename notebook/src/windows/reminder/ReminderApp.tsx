// 提醒窗口（plan §3.4.2–§3.4.4、§3.10.6、§5.4）：316 px 宽卡，顶部 78 px 天空带；非激活弹出。
// 同一时刻最多一张卡，日记补记卡优先，待办卡排队（队列在 Rust 侧）。
// 只用 reminder 窗口允许的命令：不读取任何已有历史；待办卡里的私密项永不带文字。
import { useCallback, useEffect, useState } from "react";
import { api, EV_REMINDER, errorText, onEvent } from "../../lib/ipc";
import { isComposerSubmit } from "../../lib/ime";
import { hhmm, monthDay } from "../../lib/format";
import { useDebounced, useTauriEvent } from "../../lib/hooks";
import type { EngineConfig, MakeupReceipt, ReminderPayload, TodoDto } from "../../lib/types";

const toHm = (t: string | undefined, fallback: string) => (t && t.length >= 5 ? t.slice(0, 5) : fallback);

export function ReminderApp() {
  const [payload, setPayload] = useState<ReminderPayload | null>(null);
  const [cfg, setCfg] = useState<EngineConfig | null>(null);

  const load = useCallback(() => {
    api
      .reminderPending()
      .then(setPayload)
      .catch(() => setPayload(null));
    api
      .settingsGet()
      .then(setCfg)
      .catch(() => undefined);
  }, []);

  useEffect(load, [load]);
  useTauriEvent(() => onEvent(EV_REMINDER, load), [load]);

  if (!payload) return null;
  return (
    <div className="flex h-screen items-end justify-center p-2">
      {payload.kind === "diary" ? (
        <DiaryCard
          key={`${payload.day}-${payload.slot}`}
          day={payload.day}
          slot={payload.slot}
          eveningHm={toHm(cfg?.evening_time, "20:00")}
        />
      ) : (
        <TodoCard
          key={payload.ids.join(",")}
          ids={payload.ids}
          defaultRemindHm={toHm(cfg?.todo_default_remind_time, "09:00")}
        />
      )}
    </div>
  );
}

function Sky({ evening }: { evening: boolean }) {
  return (
    <div
      className="h-[78px] rounded-t-card"
      style={{
        background: evening
          ? "linear-gradient(180deg, #0A1124, #3A3A6E 60%, #D58F73)"
          : "linear-gradient(180deg, #9EC4E2, #DCE9E4 60%, #F4DDA4)",
      }}
      aria-hidden
    />
  );
}

function DiaryCard({ day, slot, eveningHm }: { day: string; slot: "noon" | "evening"; eveningHm: string }) {
  const evening = slot === "evening";
  const [text, setText] = useState("");
  const [receipt, setReceipt] = useState<MakeupReceipt | null>(null);
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saveDraft, , cancelDraft] = useDebounced<string>((v) => {
    api.draftSave(v).catch(() => undefined);
  }, 400);

  useEffect(() => {
    api
      .draftLoad()
      .then((d) => d && setText(d.text))
      .catch(() => undefined);
  }, []);

  const close = () => void api.reminderClose("diary");
  const act = (p: Promise<unknown>) =>
    p.then(close).catch((e) => setError(errorText(e)));

  const submit = async () => {
    if (!text.trim()) return;
    cancelDraft();
    try {
      if (receipt && editing) {
        await api.makeupUpdate(receipt.token, text);
        await api.draftClear();
        setEditing(false);
      } else {
        // 后端核对 day 仍是「昨天」，并在同一事务里清掉补记草稿
        setReceipt(await api.makeupSubmit(day, text));
      }
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  // 晚间暮景深色，午间昼景浅色
  return (
    <div data-theme={evening ? "night" : "day"} className="card anim-enter w-[316px] overflow-hidden">
      <Sky evening={evening} />
      <div className="p-4">
        {receipt && !editing ? (
          <>
            <p className="text-ink-1">已记入 {monthDay(receipt.day)}</p>
            <p className="fine mt-1">{hhmm(receipt.editable_until_ms)} 前可以继续编辑或撤销，之后需要解锁往日才能再改。</p>
            <div className="mt-4 flex gap-2">
              <button className="btn" onClick={() => setEditing(true)}>
                继续编辑
              </button>
              <button
                className="btn-ghost"
                onClick={() =>
                  void api
                    .makeupUndo(receipt.token)
                    .then(() => {
                      setReceipt(null);
                      setText("");
                    })
                    .catch((e) => setError(errorText(e)))
                }
              >
                撤销
              </button>
              <button className="btn-primary ml-auto" onClick={close}>
                好
              </button>
            </div>
          </>
        ) : (
          <>
            <p className="text-label text-ink-3">{editing ? "正在更正" : "正在补记昨日"}：{day}</p>
            <p className="mt-1 text-ink-1">昨天（{monthDay(day)}）还空着 · 趁还记得，补几句吧</p>
            <textarea
              className="field text-body mt-3 min-h-[84px] resize-none !text-[15px] !leading-[26px]"
              lang="zh-CN"
              spellCheck={false}
              value={text}
              placeholder="昨天……（Ctrl + Enter 记下）"
              onChange={(e) => {
                setText(e.target.value);
                saveDraft(e.target.value);
              }}
              onKeyDown={(e) => {
                if (isComposerSubmit(e)) {
                  e.preventDefault();
                  void submit();
                }
              }}
            />
            <button className="btn-primary mt-3 w-full" disabled={!text.trim()} onClick={() => void submit()}>
              {editing ? "保存更正" : "补记昨日"}
            </button>
            {!editing && (
              <div className="mt-2 flex flex-wrap justify-between gap-1 text-xs">
                <button className="btn-ghost text-xs" onClick={() => act(api.reminderLater(day, slot))}>
                  {evening ? "不再提醒" : `稍后（${eveningHm} 再说）`}
                </button>
                <button className="btn-ghost text-xs" onClick={() => act(api.markRest(day))}>
                  昨天无事可记
                </button>
                <button className="btn-ghost text-xs" onClick={() => act(api.muteTodayReminder(day))}>
                  今天不再提醒
                </button>
              </div>
            )}
          </>
        )}
        {error && <p className="mt-2 text-xs text-rose">{error}</p>}
      </div>
    </div>
  );
}

function TodoCard({ ids, defaultRemindHm }: { ids: string[]; defaultRemindHm: string }) {
  const [items, setItems] = useState<TodoDto[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .todoRemindItems(ids)
      .then(setItems)
      .catch((e) => setError(errorText(e)));
  }, [ids]);

  const close = () => void api.reminderClose("todo");
  const shown = items.slice(0, 3);
  const rest = items.length - shown.length;

  const snoozeAll = async (untilMs: number) => {
    const settled = await Promise.allSettled(items.map((t) => api.todoSnooze(t.id, untilMs)));
    const failedItems: TodoDto[] = [];
    let firstError: unknown = null;
    settled.forEach((res, i) => {
      if (res.status === "rejected") {
        failedItems.push(items[i]);
        if (firstError === null) firstError = res.reason;
      }
    });
    if (failedItems.length === 0) {
      close();
    } else {
      setItems(failedItems);
      setError(errorText(firstError));
    }
  };

  const tomorrowDefault = () => {
    const [hh, mm] = defaultRemindHm.split(":").map((n) => Number(n));
    const h = Number.isFinite(hh) ? hh : 9;
    const m = Number.isFinite(mm) ? mm : 0;
    const d = new Date();
    d.setDate(d.getDate() + 1);
    d.setHours(h, m, 0, 0);
    return d.getTime();
  };

  const complete = async (t: TodoDto) => {
    try {
      await api.todoToggle(t.id, true);
      const left = items.filter((x) => x.id !== t.id);
      setItems(left);
      if (left.length === 0) close();
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <div className="card anim-enter w-[316px] overflow-hidden">
      <Sky evening={new Date().getHours() >= 18} />
      <div className="p-4">
        <p className="text-ink-1">有件事到点了 · 现在做，还是稍后？</p>
        <ul className="mt-3 flex flex-col gap-2">
          {shown.map((t) => (
            <li key={t.id} className="flex items-center gap-2 text-sm">
              {t.decrypt_failed ? (
                <span className="text-xs text-rose" role="alert">
                  解密失败（密钥不符或数据被改动）
                </span>
              ) : t.locked ? (
                <span className="text-ink-3">☾ 一条私密待办到点了</span>
              ) : (
                <>
                  <button
                    aria-label="完成"
                    className="h-[16px] w-[16px] shrink-0 rounded-full border-[1.5px] border-ink-3 hover:border-accent"
                    onClick={() => void complete(t)}
                  />
                  <span className="min-w-0 flex-1 truncate">{t.text}</span>
                </>
              )}
            </li>
          ))}
        </ul>
        {rest > 0 && <p className="fine mt-1">还有 {rest} 条</p>}
        <div className="mt-4 flex flex-wrap gap-1">
          <button className="btn-ghost text-xs" onClick={() => void snoozeAll(Date.now() + 10 * 60_000)}>
            10 分钟后
          </button>
          <button className="btn-ghost text-xs" onClick={() => void snoozeAll(Date.now() + 60 * 60_000)}>
            1 小时后
          </button>
          <button className="btn-ghost text-xs" onClick={() => void snoozeAll(tomorrowDefault())}>
            明早 {defaultRemindHm}
          </button>
          <button className="btn-primary ml-auto text-xs" onClick={close}>
            知道了
          </button>
        </div>
        {error && <p className="mt-2 text-xs text-rose">{error}</p>}
      </div>
    </div>
  );
}
