import clsx from "clsx";
import { Blocks, Database, GitCompareArrows, Grid3x3, LayoutDashboard, NotebookPen, PanelLeft, PieChart, Radar, Settings } from "lucide-react";
import { motion } from "motion/react";
import { useT, type TKey } from "../../i18n";
import { useApp, type View } from "../../store/app";

const ITEMS: { view: View; label: TKey; short: TKey; icon: typeof LayoutDashboard; key: string }[] = [
  { view: "backtest", label: "nav.backtest", short: "nav.backtest", icon: LayoutDashboard, key: "1" },
  { view: "compare", label: "nav.compare", short: "nav.compare", icon: GitCompareArrows, key: "2" },
  { view: "optimize", label: "nav.optimize", short: "nav.optimize", icon: Grid3x3, key: "3" },
  { view: "portfolio", label: "navPro.portfolio", short: "navPro.portfolio", icon: PieChart, key: "4" },
  { view: "builder", label: "navPro.builder", short: "navPro.builderShort", icon: Blocks, key: "5" },
  { view: "scanner", label: "navDaily.scanner", short: "navDaily.scanner", icon: Radar, key: "8" },
  { view: "paper", label: "navDaily.paper", short: "navDaily.paperShort", icon: NotebookPen, key: "9" },
  { view: "data", label: "nav.data", short: "nav.dataShort", icon: Database, key: "6" },
];

const spring = { type: "spring", stiffness: 520, damping: 40 } as const;

function RailButton({ active, label, short, onClick, children }: { active?: boolean; label: string; short: string; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      title={label}
      className={clsx(
        "group relative flex w-[58px] flex-col items-center gap-0.5 rounded-[6px] py-1.5 transition-colors duration-150",
        active ? "text-ink" : "text-ink-3 hover:text-ink",
      )}
    >
      {active && <motion.span layoutId="nav-indicator" transition={spring} className="absolute top-1.5 bottom-1.5 -left-1 w-[2px] bg-accent" />}
      <span className="relative flex h-7 w-7 items-center justify-center">
        {active && <motion.span layoutId="nav-pill" transition={spring} className="absolute inset-0 rounded-[5px] bg-surface-3 ring-1 ring-line" />}
        <span className="relative transition-transform duration-200 group-active:scale-90">{children}</span>
      </span>
      <span className="max-w-full truncate text-[9.5px] font-medium tracking-tight">{short}</span>
    </button>
  );
}

export function NavRail() {
  const { t } = useT();
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const sideOpen = useApp((s) => s.sideOpen);
  const toggleSide = useApp((s) => s.toggleSide);
  const hasSide = view === "backtest" || view === "optimize";

  return (
    <nav className="glass flex w-[66px] shrink-0 flex-col items-center gap-1 border-y-0 border-l-0 py-2">
      {ITEMS.map(({ view: v, label, short, icon: Icon, key }) => (
        <RailButton key={v} active={view === v} label={`${t(label)} (Ctrl+${key})`} short={t(short)} onClick={() => setView(v)}>
          <Icon className="h-[17px] w-[17px]" strokeWidth={1.7} />
        </RailButton>
      ))}
      <div className="flex-1" />
      {hasSide && (
        <RailButton label={t("nav.togglePanel")} short={t("nav.toggle")} onClick={toggleSide}>
          <PanelLeft className={clsx("h-[17px] w-[17px] transition-colors", sideOpen ? "text-ink" : "text-ink-3")} strokeWidth={1.7} />
        </RailButton>
      )}
      <RailButton active={view === "settings"} label={`${t("nav.settings")} (Ctrl+7)`} short={t("nav.settings")} onClick={() => setView("settings")}>
        <Settings className="h-[17px] w-[17px]" strokeWidth={1.7} />
      </RailButton>
    </nav>
  );
}
