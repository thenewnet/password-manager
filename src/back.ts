import { useEffect, useRef } from "react";
import { isPhone } from "./api";

// Nút Back của Android đi theo lịch sử trang. Mỗi màn hình đang mở chiếm một bước lịch sử,
// nên Back đóng đúng màn hình trên cùng thay vì thoát ứng dụng.

const open: { close: () => void }[] = [];
let depth = 0;
let returning = false;
let timer = 0;

function settle(delay = 0) {
  clearTimeout(timer);
  timer = window.setTimeout(() => {
    if (returning) return;
    for (; depth < open.length; depth++) history.pushState(null, "");
    if (depth > open.length) {
      returning = true;
      history.go(open.length - depth);
      depth = open.length;
    }
  }, delay);
}

addEventListener("popstate", () => {
  if (returning) {
    returning = false;
    return settle();
  }
  depth = Math.max(0, depth - 1);
  open.at(-1)?.close();
  settle(100);
});

export function useBack(active: boolean, close: () => void) {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!active || !isPhone) return;
    const layer = { close: () => latest.current() };
    open.push(layer);
    settle();
    return () => {
      open.splice(open.indexOf(layer), 1);
      settle();
    };
  }, [active]);
}
