import type { ReactNode } from "react";
import { Settings } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { formatHeaderDate } from "./format";
import type { TabId, View } from "./types";

const TABS: { id: TabId; label: string }[] = [
  { id: "today", label: "Hoy" },
  { id: "calendar", label: "Calendario" },
  { id: "pending", label: "Pendientes" },
  { id: "doctor", label: "Diag" },
];

export interface AppShellProps {
  now: Date;
  view: View;
  pendingCount: number;
  /** Hide the tab bar (onboarding). */
  showTabs: boolean;
  onNavigate: (view: View) => void;
  children: ReactNode;
}

/** Header + content + bottom tab bar. Pure props to JSX. */
export function AppShell({ now, view, pendingCount, showTabs, onNavigate, children }: AppShellProps) {
  return (
    <div className="mx-auto flex h-screen max-w-[420px] flex-col bg-background text-foreground">
      <header className="flex items-center justify-between border-b border-border px-4 py-3">
        <div>
          <h1 className="text-base font-semibold leading-tight">Puntual</h1>
          <p className="text-xs text-muted-foreground tabular-nums">{formatHeaderDate(now)}</p>
        </div>
        <Button
          variant={view === "settings" ? "secondary" : "ghost"}
          size="icon"
          aria-label="Ajustes"
          aria-pressed={view === "settings"}
          onClick={() => onNavigate("settings")}
        >
          <Settings aria-hidden />
        </Button>
      </header>
      <main className="min-h-0 flex-1 overflow-y-auto">{children}</main>
      {showTabs && (
        <nav aria-label="Secciones" className="flex border-t border-border bg-card">
          {TABS.map((tab) => {
            const label =
              tab.id === "pending" && pendingCount > 0 ? `${tab.label} (${pendingCount})` : tab.label;
            const active = view === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                aria-current={active ? "page" : undefined}
                onClick={() => onNavigate(tab.id)}
                className={cn(
                  "flex-1 px-1 py-3 text-xs font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  active ? "text-primary" : "text-muted-foreground hover:text-foreground",
                )}
              >
                {label}
              </button>
            );
          })}
        </nav>
      )}
    </div>
  );
}
