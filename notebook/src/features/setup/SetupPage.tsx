// 首次引导（plan §3.3.1、§5.4）：① 今天写的，今天随时看 → ② 子夜之后，昨天化作星光 → ③ 给往日一把锁。
// 数据库与数据密钥在第 ③ 步完成时创建；此前悬浮窗不可用。
// 本机 PIN、恢复码、备份目录在设置页（M5）补齐；这里只做必填的口令与选填的提示语。
import { useState } from "react";
import { api, errorText } from "../../lib/ipc";

const STEPS = [
  { title: "今天写的，今天随时看", body: "按 Ctrl+Alt+D 呼出悬浮条，随手记一句。当天写下的内容不用口令，随时看、随时改。" },
  { title: "子夜之后，昨天化作星光", body: "跨过日界线（默认 00:00），昨天的记录收进「往日」。之后要看，需要口令。" },
  { title: "给往日一把锁", body: "这把锁防的是身边人顺手翻看。口令至少 8 位；忘了口令又没有恢复码时，往日无法找回。" },
];

export function SetupPage({ onDone }: { onDone: () => void }) {
  const [step, setStep] = useState(0);
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [hint, setHint] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // 按 Unicode 标量值计数，与后端 Rust `pw.chars().count()` 保持一致（避免代理对 emoji 长度不一致）。
  const pwLen = Array.from(pw).length;
  const strength = pwLen >= 14 ? "强" : pwLen >= 10 ? "中" : pwLen >= 8 ? "弱" : "太短";

  const finish = async () => {
    if (pwLen < 8) return setError("口令至少 8 位");
    if (pw !== pw2) return setError("两次输入的口令不一致");
    if (hint && pw && hint.includes(pw)) return setError("提示语里不要写口令本身");
    setBusy(true);
    setError(null);
    try {
      await api.setupComplete(pw, hint.trim() || null);
      onDone();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const s = STEPS[step];
  return (
    <div className="flex h-screen items-center justify-center bg-bg-0">
      <div className="card anim-enter w-[420px] p-8">
        <p className="text-label text-ink-3">
          {step + 1} / {STEPS.length}
        </p>
        <h1 className="mt-2 font-disp text-2xl font-light">{s.title}</h1>
        <p className="mt-3 text-ink-2">{s.body}</p>

        {step === 2 && (
          <div className="mt-6 flex flex-col gap-3">
            <label className="flex flex-col gap-1 text-sm">
              口令（至少 8 位）
              <input type="password" className="field" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} />
              {pw && <span className="fine">强度：{strength}</span>}
            </label>
            <label className="flex flex-col gap-1 text-sm">
              再输一次
              <input type="password" className="field" value={pw2} onChange={(e) => setPw2(e.target.value)} />
            </label>
            <label className="flex flex-col gap-1 text-sm">
              提示语（选填，界面默认折叠；不要写口令本身）
              <input className="field" value={hint} onChange={(e) => setHint(e.target.value)} />
            </label>
            <p className="fine">建议同时开启系统的 BitLocker 全盘加密：丢电脑时它比这把锁更重要。</p>
          </div>
        )}

        {error && <p className="anim-shake mt-4 text-sm text-rose">{error}</p>}

        <div className="mt-8 flex justify-between">
          <button className="btn-ghost" disabled={step === 0 || busy} onClick={() => setStep(step - 1)}>
            上一步
          </button>
          {step < STEPS.length - 1 ? (
            <button className="btn-primary" onClick={() => setStep(step + 1)}>
              下一步
            </button>
          ) : (
            <button className="btn-primary" disabled={busy} onClick={() => void finish()}>
              {busy ? "正在上锁……" : "完成"}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
