import type { SettingRowProps } from "./types";

export function SettingRow({
  icon: Icon,
  label,
  desc,
  action,
  danger,
  divider = true,
  stacked,
  onClick,
  children,
}: SettingRowProps) {
  const className = [
    "setting-item",
    action ? "action" : "",
    danger ? "danger" : "",
    stacked ? "stacked" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <>
      <div
        className={className}
        role={onClick ? "button" : "group"}
        aria-label={label}
        tabIndex={onClick ? 0 : undefined}
        onClick={onClick}
        onKeyDown={onClick && ((e) => {
          if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
          e.preventDefault();
          onClick();
        })}
      >
        <div className="setting-icon-bg">
          <Icon size={14} strokeWidth={1.5} />
        </div>
        <div className="setting-info">
          <span className="setting-label">{label}</span>
          {desc && <span className="setting-desc">{desc}</span>}
        </div>
        {children}
      </div>
      {divider && <div className="setting-divider" />}
    </>
  );
}
