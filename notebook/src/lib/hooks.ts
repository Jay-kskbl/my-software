// 通用 React 钩子。
import { useEffect, useRef, useState } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";

/** 订阅一个 Tauri 事件，组件卸载时自动退订。 */
export function useTauriEvent(subscribe: () => Promise<UnlistenFn>, deps: unknown[] = []): void {
  useEffect(() => {
    let un: UnlistenFn | null = null;
    let disposed = false;
    subscribe().then((fn) => {
      if (disposed) fn();
      else un = fn;
    });
    return () => {
      disposed = true;
      if (un) un();
    };
    // 订阅函数按 deps 重建
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
}

/**
 * 防抖调用（草稿 400 ms 落盘，§3.2.2）。返回 [schedule, flush, cancel]；卸载前自动 flush。
 * 提交时用 cancel 而不是 flush：后端在同一事务里清掉草稿，挂着的定时器若再执行会把旧文字写回去。
 */
export function useDebounced<T>(fn: (v: T) => void, ms: number): [(v: T) => void, () => void, () => void] {
  const timer = useRef<number | null>(null);
  const pending = useRef<{ v: T } | null>(null);
  const fnRef = useRef(fn);
  fnRef.current = fn;

  const flush = () => {
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    if (pending.current) {
      const { v } = pending.current;
      pending.current = null;
      fnRef.current(v);
    }
  };
  const schedule = (v: T) => {
    pending.current = { v };
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(flush, ms);
  };
  const cancel = () => {
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    pending.current = null;
  };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => flush, []);
  return [schedule, flush, cancel];
}

/** 页面可见时每隔 ms 以及窗口获得焦点时递增，用来触发依赖当前时刻的重算（§3.10.3）。 */
export function useTicker(ms: number): number {
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") setTick((t) => t + 1);
    }, ms);
    const onFocus = () => setTick((t) => t + 1);
    window.addEventListener("focus", onFocus);
    return () => {
      window.clearInterval(id);
      window.removeEventListener("focus", onFocus);
    };
  }, [ms]);
  return tick;
}
