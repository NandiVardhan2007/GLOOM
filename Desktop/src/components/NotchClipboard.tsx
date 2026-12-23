import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Check, Copy, Trash2 } from "lucide-react";
import { useT } from "../i18n";

export type ClipboardItem = { id: string; text: string };

export function useClipboardHistory(enabled: boolean) {
  const [items, setItems] = useState<ClipboardItem[]>([]);

  useEffect(() => {
    if (!enabled) {
      setItems([]);
      return;
    }
    const unlisten = listen<ClipboardItem[]>("clipboard-history-updated", (e) => setItems(e.payload));
    invoke<ClipboardItem[]>("get_clipboard_history").then(setItems).catch(() => { });
    return () => { unlisten.then((fn) => fn()); };
  }, [enabled]);

  return items;
}

export function NotchClipboard({ items }: { items: ClipboardItem[] }) {
  const t = useT();
  const [copied, setCopied] = useState<string | null>(null);

  const copy = (text: string) => {
    invoke("copy_text", { text }).then(() => {
      // Copying moves the entry to the top under a new id, so track it by text.
      setCopied(text);
      setTimeout(() => setCopied((cur) => (cur === text ? null : cur)), 1200);
    }).catch(() => { });
  };

  return (
    <div className="shelf-panel" onClick={(e) => e.stopPropagation()}>
      {items.length === 0 ? (
        <div className="shelf-empty">{t("clipboard.empty")}</div>
      ) : (
        <>
          <div className="clip-list">
            {items.map((item) => (
              <button key={item.id} type="button" className="clip-item" title={item.text.slice(0, 1000)} onClick={() => copy(item.text)}>
                <span className="clip-text">{copied === item.text ? t("shelf.copied") : item.text.trim().slice(0, 200)}</span>
                {copied === item.text ? <Check size={12} strokeWidth={2.4} /> : <Copy size={12} strokeWidth={2} />}
              </button>
            ))}
          </div>
          <button type="button" className="shelf-clear" onClick={() => invoke("clear_clipboard_history").catch(() => { })}>
            <Trash2 size={12} strokeWidth={2} />
            {t("shelf.clear")}
          </button>
        </>
      )}
    </div>
  );
}
