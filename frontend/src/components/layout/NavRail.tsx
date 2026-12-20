import clsx from "clsx";
import { Database, GitCompareArrows, Grid3x3, LayoutDashboard, PanelLeft, Settings } from "lucide-react";
import { useApp, type View } from "../../store/app";

const ITEMS: { view: View; label: string; icon: typeof LayoutDashboard; key: string }[] = [
  { view: "backtest", label: "Backtest", icon: LayoutDashboard, key: "1" },
  { view: "compare", label: "Compare", icon: GitCompareArrows, key: "2" },
  { view: "optimize", label: "Optimize", icon: Grid3x3, key: "3" },
  { view: "data", label: "Data & History", icon: Database, key: "4" },
];

function RailButton({ active, label, onClick, children }: { active?: boolean; label: string; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      title={label}
      className={clsx(
        "group relative flex w-12 flex-col items-center gap-0.5 rounded-lg py-1.5 transition-colors",
        active ? "text-accent" : "text-ink-3 hover:bg-surface-3 hover:text-ink",
      )}
    >
      {active && <span className="absolute top-1.5 bottom-1.5 -left-1.5 w-[3px] rounded-r-full bg-accent" />}
      <span className={clsx("flex h-7 w-7 items-center justify-center rounded-md", active && "bg-accent-soft")}>{children}</span>
      <span className="text-[9.5px] font-medium">{label.split(" ")[0]}</span>
    </button>
  );
}

export function NavRail() {
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const sideOpen = useApp((s) => s.sideOpen);
  const toggleSide = useApp((s) => s.toggleSide);
  const hasSide = view === "backtest" || view === "optimize";

  return (
    <nav className="glass flex w-[60px] shrink-0 flex-col items-center gap-1 border-y-0 border-l-0 py-2">
      {ITEMS.map(({ view: v, label, icon: Icon, key }) => (
        <RailButton key={v} active={view === v} label={`${label} (Ctrl+${key})`} onClick={() => setView(v)}>
          <Icon className="h-[17px] w-[17px]" strokeWidth={1.8} />
        </RailButton>
      ))}
      <div className="flex-1" />
      {hasSide && (
        <RailButton label="Toggle parameters panel (Ctrl+B)" onClick={toggleSide} active={false}>
          <PanelLeft className={clsx("h-[17px] w-[17px]", sideOpen && "text-accent")} strokeWidth={1.8} />
        </RailButton>
      )}
      <RailButton active={view === "settings"} label="Settings (Ctrl+5)" onClick={() => setView("settings")}>
        <Settings className="h-[17px] w-[17px]" strokeWidth={1.8} />
      </RailButton>
    </nav>
  );
}
