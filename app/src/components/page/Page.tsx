/**
 * Shared building blocks for the collection pages (Scheduled, Inbox,
 * Projects, Connectors). Wireframe: docs/wireframes/list-pages.html.
 *
 * Rules the pages rely on:
 *  - one width (960px), one header, one empty state
 *  - time-ordered things use ListGroup/ListRow, things you open use CardGrid/Card
 *  - status is a text Badge, never a colored dot
 *  - destructive actions go through useConfirm, never window.confirm
 */

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
  type ButtonHTMLAttributes,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { ChevronDown, MoreHorizontal, X } from "lucide-react";
import { cn } from "../../lib/cn";
import { GlideGroup } from "../Glide";
import { menuPlacement } from "../../lib/menu";

// ---- Page shell ----

/** Set by Settings when it shows a whole page (Connected apps, Skills, Usage)
 *  as one of its sections: the page then drops its own scroller and width and
 *  takes the Settings section header instead. */
export const EmbeddedPage = createContext<{ title?: string; subtitle?: ReactNode } | null>(null);

export function PageShell({
  title,
  subtitle,
  actions,
  toolbar,
  children,
}: {
  title: string;
  subtitle?: ReactNode;
  actions?: ReactNode;
  toolbar?: ReactNode;
  children: ReactNode;
}) {
  const embedded = useContext(EmbeddedPage);
  if (embedded) {
    title = embedded.title ?? title;
    subtitle = embedded.subtitle ?? subtitle;
    return (
      <div className="flex min-h-full flex-col">
        <header className="mb-5 flex items-start justify-between gap-4">
          <div className="min-w-0">
            <h2 className="text-[17px] font-semibold tracking-tight text-ink">{title}</h2>
            {subtitle && <p className="mt-1 text-[13px] leading-5 text-ink-muted">{subtitle}</p>}
          </div>
          {actions && <div className="flex shrink-0 items-center gap-1.5">{actions}</div>}
        </header>
        {toolbar && <div className="mb-4 flex flex-wrap items-center justify-between gap-2">{toolbar}</div>}
        {children}
      </div>
    );
  }
  return (
    <div className="flex h-full min-w-0 flex-1 flex-col overflow-hidden bg-paper">
      <div className="flex-1 overflow-y-auto">
        <div className="mx-auto flex min-h-full w-full max-w-[960px] flex-col px-6 pb-16 pt-8">
          <header className="mb-5 flex flex-wrap items-end justify-between gap-3">
            <div className="min-w-0">
              <h1 className="text-[22px] font-semibold tracking-tight text-ink">{title}</h1>
              {subtitle && <p className="mt-0.5 text-[13px] text-ink-muted">{subtitle}</p>}
            </div>
            {actions && <div className="flex shrink-0 items-center gap-1.5">{actions}</div>}
          </header>
          {toolbar && <div className="mb-4 flex flex-wrap items-center justify-between gap-2">{toolbar}</div>}
          {children}
        </div>
      </div>
    </div>
  );
}

export function SectionHeading({
  title,
  count,
  description,
  action,
  className,
}: {
  title: string;
  count?: number;
  description?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("mb-2.5 mt-8", className)}>
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-[13px] font-semibold text-ink">
          {title}
          {count !== undefined && <span className="ml-1.5 font-normal text-ink-faint">{count}</span>}
        </h2>
        {action}
      </div>
      {description && (
        <p className="mt-0.5 max-w-[60ch] text-[12.5px] leading-relaxed text-ink-muted">{description}</p>
      )}
    </div>
  );
}

// ---- Buttons ----

/** A quiet "Advanced" / "More" fold: closed by default, so the page stays short. */
export function Fold({
  title,
  hint,
  open,
  onToggle,
  children,
}: {
  title: string;
  hint?: ReactNode;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={id}
        onClick={onToggle}
        className="press ring-focus -mx-1 flex w-full items-center gap-1.5 rounded-lg px-1 py-1.5 text-left text-[13px] font-semibold text-ink transition-colors hover:bg-state-hover"
      >
        <ChevronDown
          className={cn("h-4 w-4 text-ink-muted transition-transform duration-200 ease-smooth motion-reduce:transition-none", !open && "-rotate-90")}
        />
        {title}
        {hint && <span className="ml-1 text-[12px] font-normal text-ink-muted">{hint}</span>}
      </button>
      {/* Always rendered, so Settings search can find what is inside and open the fold. */}
      <div
        id={id}
        data-fold=""
        hidden={!open}
        className={open ? "mt-3 flex animate-fold-in flex-col gap-4 motion-reduce:animate-none" : "hidden"}
      >
        {children}
      </div>
    </section>
  );
}

export function Button({
  variant = "secondary",
  icon,
  children,
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "primary" | "secondary" | "danger";
  icon?: ReactNode;
}) {
  return (
    <button
      type="button"
      className={cn(
        "press ring-focus inline-flex h-8 shrink-0 items-center justify-center gap-1.5 whitespace-nowrap rounded-lg px-3 text-[12.5px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-40 [&_svg]:h-3.5 [&_svg]:w-3.5",
        variant === "primary" && "bg-ink text-paper hover:bg-ink/90",
        variant === "secondary" && "border border-line bg-paper text-ink hover:bg-state-hover",
        // Ink text on a red tint: red text on it fell to ~2-3:1 in most themes.
        // contrast.test.ts holds this pair to 4.5:1 in every theme.
        variant === "danger" && "border border-error/50 bg-error/10 text-ink hover:bg-error/15",
        className,
      )}
      {...rest}
    >
      {icon}
      {children}
    </button>
  );
}

/** Small square icon-only button used inside rows and cards. */
export function RowIconButton({
  label,
  children,
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className={cn(
        "press ring-focus inline-flex h-7 w-7 items-center justify-center rounded-md text-ink-faint transition-colors hover:bg-state-hover hover:text-ink disabled:opacity-40 [&_svg]:h-3.5 [&_svg]:w-3.5",
        className,
      )}
      {...rest}
    >
      {children}
    </button>
  );
}

// ---- Small pieces ----

export type Tone = "neutral" | "success" | "warning" | "error" | "info";

const TILE_TONE: Record<Tone, string> = {
  neutral: "border-line bg-paper text-ink-muted",
  success: "border-success/20 bg-success/10 text-success",
  warning: "border-warning/25 bg-warning/10 text-warning",
  error: "border-error/20 bg-error/10 text-error",
  info: "border-info/20 bg-info/10 text-info",
};

export function IconTile({
  tone = "neutral",
  size = "md",
  style,
  className,
  children,
}: {
  tone?: Tone;
  size?: "md" | "lg";
  style?: React.CSSProperties;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      style={style}
      className={cn(
        "flex shrink-0 items-center justify-center overflow-hidden border",
        size === "md" ? "h-8 w-8 rounded-[9px] [&_svg]:h-4 [&_svg]:w-4" : "h-10 w-10 rounded-xl [&_svg]:h-[18px] [&_svg]:w-[18px]",
        TILE_TONE[tone],
        className,
      )}
    >
      {children}
    </div>
  );
}

// Status tones tint the pill and add a dot; the words stay ink, because the
// status colours themselves are too light to read as small text (success on
// paper is about 2:1).
const BADGE_TONE: Record<Tone, string> = {
  neutral: "border-line bg-paper text-ink-muted",
  success: "border-success/30 bg-success/10 text-ink",
  warning: "border-warning/35 bg-warning/10 text-ink",
  error: "border-error/30 bg-error/10 text-ink",
  info: "border-info/30 bg-info/10 text-ink",
};

const BADGE_DOT: Record<Tone, string> = { neutral: "", success: "bg-success", warning: "bg-warning", error: "bg-error", info: "bg-info" };

export function Badge({ tone = "neutral", children }: { tone?: Tone; children: ReactNode }) {
  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center gap-1 rounded-full border px-2 py-px text-[10.5px] font-medium leading-4",
        BADGE_TONE[tone],
      )}
    >
      {tone !== "neutral" && <span aria-hidden className={cn("h-1.5 w-1.5 shrink-0 rounded-full", BADGE_DOT[tone])} />}
      {children}
    </span>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean;
  onChange: () => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation();
        onChange();
      }}
      className={cn(
        "press ring-focus relative inline-flex h-[18px] w-8 shrink-0 items-center rounded-full border transition-colors disabled:opacity-50",
        // Off state: ink-soft border and knob, so the control reads at 3:1 or
        // more on every surface in every theme (line and ink-faint didn't).
        checked ? "border-transparent bg-accent" : "border-ink-soft bg-paper-sunken",
      )}
    >
      <span
        className={cn(
          "pointer-events-none h-3 w-3 rounded-full shadow-sm transition-transform",
          checked ? "translate-x-[15px] bg-paper" : "translate-x-[2px] bg-ink-soft",
        )}
      />
    </button>
  );
}

const selectClass =
  "ring-focus w-full cursor-pointer appearance-none rounded-lg border border-line bg-paper px-3 py-1.5 pr-9 text-[12.5px] text-ink transition-colors hover:border-line-strong focus:border-line-strong focus:outline-none";

/** A native select, for choices too many or too long for a segmented control. */
export function Select({ value, onChange, children, label }: { value: string; onChange: (v: string) => void; children: ReactNode; label: string }) {
  return (
    <div className="relative w-56 max-w-full">
      <select value={value} onChange={(e) => onChange(e.target.value)} aria-label={label} className={selectClass}>
        {children}
      </select>
      <ChevronDown className="pointer-events-none absolute right-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-ink-muted" />
    </div>
  );
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: { value: T; label: string; count?: number }[];
  value: T;
  onChange: (v: T) => void;
  label: string;
}) {
  return (
    // An ink overlay, so it reads on a page and on a raised dialog alike.
    <div role="tablist" aria-label={label} className="inline-flex rounded-lg bg-state-selected p-0.5">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="tab"
          aria-selected={value === o.value}
          onClick={() => onChange(o.value)}
          className={cn(
            "press ring-focus whitespace-nowrap rounded-md px-2.5 py-1 text-[12px] transition-colors",
            value === o.value
              ? "bg-paper font-medium text-ink shadow-sm"
              : "text-ink-soft hover:text-ink",
          )}
        >
          {o.label}
          {o.count !== undefined && <span className="ml-1 text-ink-faint">{o.count}</span>}
        </button>
      ))}
    </div>
  );
}

export function SearchField({
  value,
  onChange,
  placeholder,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder: string;
}) {
  return (
    <input
      type="search"
      value={value}
      onChange={(e) => onChange(e.target.value)}
      placeholder={placeholder}
      aria-label={placeholder}
      className="h-8 w-full max-w-[240px] rounded-lg border border-line bg-paper px-3 text-[12.5px] text-ink placeholder:text-ink-faint focus:border-line-strong focus:outline-none"
    />
  );
}

// ---- List pattern ----

export function ListGroup({ children }: { children: ReactNode }) {
  return (
    // No overflow-hidden: row menus must be able to hang outside the group.
    <ul className="divide-y divide-line rounded-2xl border border-line bg-paper-raised [&>li:first-child]:rounded-t-2xl [&>li:last-child]:rounded-b-2xl">
      {children}
    </ul>
  );
}

/**
 * One row. The main area (icon, title, meta) is a single button; `actions`
 * show on hover/focus, `trailing` is always visible. `children` render under
 * the row when `expanded` is true.
 */
export function ListRow({
  icon,
  title,
  meta,
  trailing,
  actions,
  onClick,
  muted,
  expanded,
  children,
}: {
  icon: ReactNode;
  title: ReactNode;
  meta?: ReactNode;
  trailing?: ReactNode;
  actions?: ReactNode;
  onClick?: () => void;
  muted?: boolean;
  expanded?: boolean;
  children?: ReactNode;
}) {
  const main = (
    <>
      {icon}
      <div className="min-w-0 flex-1">
        <div className={cn("truncate text-[13px]", muted ? "text-ink-muted" : "font-semibold text-ink")}>{title}</div>
        {meta && <div className="truncate text-[12px] text-ink-muted">{meta}</div>}
      </div>
    </>
  );
  return (
    <li className={cn("group transition-colors", !expanded && "hover:bg-state-hover", expanded && "bg-state-hover")}>
      <div className="flex items-center gap-3 px-3.5 py-2.5">
        {onClick ? (
          <button
            type="button"
            onClick={onClick}
            aria-expanded={children !== undefined ? !!expanded : undefined}
            className="ring-focus flex min-w-0 flex-1 items-center gap-3 rounded-lg text-left"
          >
            {main}
          </button>
        ) : (
          <div className="flex min-w-0 flex-1 items-center gap-3">{main}</div>
        )}
        {actions && (
          <div className="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity focus-within:opacity-100 group-hover:opacity-100">
            {actions}
          </div>
        )}
        {trailing && (
          <div className="flex shrink-0 items-center gap-2 text-[11.5px] text-ink-faint">{trailing}</div>
        )}
      </div>
      {expanded && children && <div className="px-3.5 pb-3.5 pl-[58px]">{children}</div>}
    </li>
  );
}

// ---- Card grid pattern ----

export function CardGrid({ children }: { children: ReactNode }) {
  return <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">{children}</div>;
}

/**
 * A card you open. `corner` (badge or star) sits top-right and `menu` shows
 * there on hover; both live outside the main button so they can be clickable.
 */
export function Card({
  icon,
  title,
  description,
  footer,
  corner,
  menu,
  onClick,
}: {
  icon: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  footer?: ReactNode;
  corner?: ReactNode;
  menu?: ReactNode;
  onClick: () => void;
}) {
  return (
    <div className="group relative rounded-2xl border border-line bg-paper-raised transition-colors hover:border-line-strong">
      <button
        type="button"
        onClick={onClick}
        className="ring-focus flex h-full min-h-[136px] w-full flex-col gap-2 rounded-2xl p-4 text-left"
      >
        {icon}
        <div className="mt-1 truncate pr-2 text-[14px] font-semibold text-ink">{title}</div>
        {description && (
          <p className="line-clamp-2 text-[12.5px] leading-[18px] text-ink-muted">{description}</p>
        )}
        {footer && (
          <div className="mt-auto flex items-center justify-between gap-2 pt-1 text-[11.5px] text-ink-faint">
            {footer}
          </div>
        )}
      </button>
      {(corner || menu) && (
        <div className="absolute right-3 top-3 flex items-center gap-1">
          {menu && <div className="opacity-0 transition-opacity focus-within:opacity-100 group-hover:opacity-100">{menu}</div>}
          {corner}
        </div>
      )}
    </div>
  );
}

// ---- Empty state ----

export function EmptyState({
  icon,
  title,
  body,
  action,
  compact,
}: {
  icon: ReactNode;
  title: string;
  body?: ReactNode;
  action?: ReactNode;
  compact?: boolean;
}) {
  return (
    <div
      className={cn(
        "flex flex-col items-center rounded-2xl border border-dashed border-line-strong text-center",
        // A page-level empty state fills the page instead of a short box over blank space.
        compact ? "px-6 py-8" : "flex-1 justify-center px-6 py-14",
      )}
    >
      <IconTile size="lg">{icon}</IconTile>
      <h3 className="mt-3 text-[13.5px] font-semibold text-ink">{title}</h3>
      {body && <p className="mt-1 max-w-[42ch] text-[12.5px] leading-relaxed text-ink-muted">{body}</p>}
      {action && <div className="mt-4">{action}</div>}
    </div>
  );
}

// ---- Overflow menu ----

export interface MenuItem {
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
  danger?: boolean;
  /** Draw a hairline above this item, to start a new group. */
  divider?: boolean;
}

/**
 * A "more" menu. It opens toward the side with more room and scrolls inside
 * when the window is too short. Pass `trigger` for a labelled button instead
 * of the ••• icon.
 */
export function OverflowMenu({
  items,
  label = "More actions",
  trigger,
  className,
}: {
  items: MenuItem[];
  label?: string;
  trigger?: { text: string; icon?: ReactNode };
  className?: string;
}) {
  const [open, setOpen] = useState(false);
  const [place, setPlace] = useState({ dropDown: true, maxHeight: 400 });
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const toggle = (e: { stopPropagation(): void }) => {
    e.stopPropagation();
    if (!open) setPlace(menuPlacement(ref.current));
    setOpen((v) => !v);
  };

  return (
    <div ref={ref} className="relative">
      {trigger ? (
        <Button icon={trigger.icon} aria-haspopup="menu" aria-expanded={open} onClick={toggle}>
          {trigger.text}
        </Button>
      ) : (
        <RowIconButton label={label} aria-haspopup="menu" aria-expanded={open} onClick={toggle}>
          <MoreHorizontal />
        </RowIconButton>
      )}
      {open && (
        <GlideGroup
          role="menu"
          aria-label={trigger?.text ?? label}
          style={{ maxHeight: place.maxHeight }}
          className={cn(
            "absolute right-0 z-40 w-40 animate-menu-in overflow-y-auto overscroll-contain rounded-xl border border-line bg-paper-raised p-1 shadow-pop",
            place.dropDown ? "top-full mt-1 origin-top-right" : "bottom-full mb-1 origin-bottom-right",
            className,
          )}
          highlightClassName="rounded-lg"
        >
          {items.map((it) => (
            <div key={it.label} className={cn(it.divider && "mt-1 border-t border-line-soft pt-1")}>
              <button
                type="button"
                role="menuitem"
                data-glide=""
                onClick={(e) => {
                  e.stopPropagation();
                  setOpen(false);
                  it.onSelect();
                }}
                className={cn(
                  "press flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12.5px] [&_svg]:h-3.5 [&_svg]:w-3.5 [&_svg]:shrink-0",
                  "focus-visible:outline-none",
                  it.danger ? "text-error" : "text-ink",
                )}
              >
                {it.icon}
                <span className="min-w-0 truncate">{it.label}</span>
              </button>
            </div>
          ))}
        </GlideGroup>
      )}
    </div>
  );
}

// ---- Dialog ----

/** Text input / textarea styling shared by dialogs and forms on the collection pages. */
export const inputClass =
  "ring-focus w-full rounded-lg border border-line bg-paper px-3 py-2 text-[13px] text-ink placeholder:text-ink-faint focus:border-line-strong focus:outline-none";

export function Field({
  label,
  hint,
  htmlFor,
  optional,
  children,
}: {
  label: string;
  hint?: ReactNode;
  htmlFor?: string;
  optional?: boolean;
  children: ReactNode;
}) {
  return (
    <div>
      <label htmlFor={htmlFor} className="mb-1.5 block text-[12.5px] font-medium text-ink">
        {label}
        {optional && <span className="ml-1 font-normal text-ink-faint">(optional)</span>}
      </label>
      {children}
      {hint && <p className="mt-1.5 text-[11.5px] leading-relaxed text-ink-faint">{hint}</p>}
    </div>
  );
}

/**
 * Keyboard focus for a modal: focus moves into it when it opens (unless a
 * field inside already took it with autoFocus), Tab and Shift+Tab cycle
 * inside it, and when it closes focus goes back to what opened it.
 */
export function useModalFocus() {
  const ref = useRef<HTMLDivElement>(null);
  // Read during the first render: by the time effects run, autoFocus inside has moved focus.
  const [opener] = useState(() => document.activeElement);
  // What had focus inside: kept across StrictMode's second effect run, whose cleanup moved focus back out.
  const inner = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const el = ref.current;
    if (el?.contains(document.activeElement)) inner.current = document.activeElement as HTMLElement;
    else (inner.current?.isConnected ? inner.current : el)?.focus();
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [opener]);
  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (e.key !== "Tab" || !ref.current) return;
    const items = Array.from(
      ref.current.querySelectorAll<HTMLElement>(
        'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
      ),
    ).filter((n) => n.getClientRects().length > 0);
    if (items.length === 0) return e.preventDefault();
    const first = items[0];
    const last = items[items.length - 1];
    const at = document.activeElement;
    if (e.shiftKey && (at === first || at === ref.current)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && at === last) {
      e.preventDefault();
      first.focus();
    }
  };
  return { ref, onKeyDown, tabIndex: -1 };
}

/** A centered dialog with a title, a close button, a scrolling body and a button row. Escape closes it; Tab stays inside. */
export function Dialog({
  title,
  description,
  onClose,
  footer,
  width = 480,
  children,
}: {
  title: string;
  description?: ReactNode;
  onClose: () => void;
  footer?: ReactNode;
  width?: number;
  children: ReactNode;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClose]);
  const focus = useModalFocus();

  return (
    <div
      className="fixed inset-0 z-[200] flex items-center justify-center bg-black/30 px-4 backdrop-blur-sm animate-fade-in"
      // mousedown, not click: dragging a text selection out of the dialog shouldn't close it.
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        {...focus}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        style={{ maxWidth: width }}
        className="flex max-h-[85vh] w-full flex-col rounded-2xl border border-line bg-paper-raised shadow-pop outline-none"
      >
        <div className="flex items-start justify-between gap-3 px-5 pb-1 pt-4">
          <div className="min-w-0">
            <h2 className="text-[14.5px] font-semibold text-ink">{title}</h2>
            {description && <p className="mt-0.5 text-[12.5px] leading-relaxed text-ink-muted">{description}</p>}
          </div>
          <RowIconButton label="Close" onClick={onClose} className="-mr-1.5 -mt-0.5 shrink-0">
            <X />
          </RowIconButton>
        </div>
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">{children}</div>
        {footer && <div className="flex items-center justify-end gap-2 px-5 pb-4">{footer}</div>}
      </div>
    </div>
  );
}

// ---- Confirm dialog ----

interface ConfirmOptions {
  title: string;
  body?: string;
  confirmLabel: string;
  /** "danger" (default) for removals; "primary" for consequential but non-destructive changes. */
  variant?: "danger" | "primary";
}

/**
 * Promise-based replacement for window.confirm:
 *   const [confirmDialog, confirm] = useConfirm();
 *   if (await confirm({ title, confirmLabel })) ...
 *   return <>{...}{confirmDialog}</>
 */
export function useConfirm(): [ReactNode, (o: ConfirmOptions) => Promise<boolean>] {
  const [pending, setPending] = useState<(ConfirmOptions & { resolve: (v: boolean) => void }) | null>(null);

  const ask = useCallback(
    (o: ConfirmOptions) => new Promise<boolean>((resolve) => setPending({ ...o, resolve })),
    [],
  );

  const close = useCallback(
    (v: boolean) => {
      pending?.resolve(v);
      setPending(null);
    },
    [pending],
  );

  useEffect(() => {
    if (!pending) return;
    // Escape closes only the confirm, even when it sits over a Dialog: catch it
    // first (capture phase) and stop it there. Enter is left to the focused
    // button, so Enter on Cancel cancels.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      close(false);
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [pending, close]);

  const node = pending ? <ConfirmPanel {...pending} close={close} /> : null;

  return [node, ask];
}

function ConfirmPanel({ title, body, confirmLabel, variant, close }: ConfirmOptions & { close: (v: boolean) => void }) {
  const focus = useModalFocus();
  return (
    <div
      className="fixed inset-0 z-[300] flex items-center justify-center bg-black/30 px-4 backdrop-blur-sm animate-fade-in"
      onClick={() => close(false)}
    >
      <div
        {...focus}
        role="alertdialog"
        aria-modal="true"
        aria-label={title}
        className="w-full max-w-[380px] rounded-2xl border border-line bg-paper-raised p-5 shadow-pop max-h-[calc(100vh-32px)] overflow-y-auto outline-none"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 className="text-[14.5px] font-semibold text-ink">{title}</h2>
        {body && <p className="mt-1.5 text-[12.5px] leading-relaxed text-ink">{body}</p>}
        <div className="mt-5 flex justify-end gap-2">
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant={variant ?? "danger"} autoFocus onClick={() => close(true)}>
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}
