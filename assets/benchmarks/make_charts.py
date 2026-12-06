"""Generate the OBS comparison charts used by README.md."""

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.ticker import FuncFormatter

BG = "#15151c"
PANEL = "#1b1b24"
TEXT = "#f1f1f6"
MUTED = "#b0b0bc"
GRID = "#2f2f3b"
ALIVE = "#ff4757"
OBS = "#8e8e9b"

plt.rcParams.update(
    {
        "font.family": "DejaVu Sans",
        "text.color": TEXT,
        "axes.labelcolor": MUTED,
        "xtick.color": MUTED,
        "ytick.color": MUTED,
        "axes.edgecolor": GRID,
    }
)


def style_axis(ax):
    ax.set_facecolor(PANEL)
    for spine in ax.spines.values():
        spine.set_color(GRID)
    ax.grid(axis="y", color=GRID, linewidth=0.8, alpha=0.8)
    ax.set_axisbelow(True)


def cpu_charts():
    fig, axes = plt.subplots(1, 2, figsize=(12, 5.2), dpi=170)
    fig.patch.set_facecolor(BG)
    fig.subplots_adjust(left=0.08, right=0.97, top=0.74, bottom=0.16, wspace=0.34)

    labels = ["OBS", "Alive"]
    colors = [OBS, ALIVE]
    values = [0.865, 0.32]
    errors = [[0.085, 0.09], [0.085, 0.09]]

    ax = axes[0]
    style_axis(ax)
    bars = ax.bar(labels, values, color=colors, width=0.52)
    ax.errorbar(
        labels,
        values,
        yerr=errors,
        fmt="none",
        ecolor=TEXT,
        elinewidth=1.2,
        capsize=6,
        alpha=0.7,
    )
    ax.set_ylim(0, 1.0)
    ax.set_ylabel("seconds of CPU time")
    ax.set_title("Encoder CPU time", color=TEXT, fontsize=15, pad=14, loc="left")
    for bar, value in zip(bars, values):
        ax.text(
            bar.get_x() + bar.get_width() / 2,
            value / 2,
            f"{value:.2f} s",
            ha="center",
            va="center",
            color=TEXT,
            fontsize=12,
            fontweight="bold",
        )

    ax = axes[1]
    style_axis(ax)
    values = [10.8, 4.0]
    errors = [[1.05, 1.1], [1.05, 1.1]]
    bars = ax.bar(labels, values, color=colors, width=0.52)
    ax.errorbar(
        labels,
        values,
        yerr=errors,
        fmt="none",
        ecolor=TEXT,
        elinewidth=1.2,
        capsize=6,
        alpha=0.7,
    )
    ax.set_ylim(0, 14)
    ax.yaxis.set_major_formatter(FuncFormatter(lambda value, _: f"{value:.0f}%"))
    ax.set_ylabel("share of one CPU core")
    ax.set_title("Average CPU usage", color=TEXT, fontsize=15, pad=14, loc="left")
    for bar, value in zip(bars, values):
        ax.text(
            bar.get_x() + bar.get_width() / 2,
            value / 2,
            f"{value:.1f}%",
            ha="center",
            va="center",
            color=TEXT,
            fontsize=12,
            fontweight="bold",
        )

    fig.suptitle(
        "Full screen · 1440p · 60 fps · ~40 Mbps",
        color=TEXT,
        fontsize=19,
        fontweight="bold",
        x=0.08,
        ha="left",
        y=0.90,
    )
    fig.text(
        0.08,
        0.82,
        "8-second samples · bars = mean · whiskers = min–max · lower is better",
        color=MUTED,
        fontsize=11.5,
        ha="left",
    )
    fig.savefig("assets/benchmarks/cpu.png", facecolor=BG)
    plt.close(fig)


def vmaf_chart():
    fig, ax = plt.subplots(figsize=(12, 5.2), dpi=170)
    fig.patch.set_facecolor(BG)
    fig.subplots_adjust(left=0.08, right=0.97, top=0.74, bottom=0.16)
    style_axis(ax)

    labels = ["OBS", "Alive"]
    values = [94.63, 94.51]
    bars = ax.bar(labels, values, color=[OBS, ALIVE], width=0.5)
    ax.set_ylim(90, 100)
    ax.set_ylabel("VMAF")
    ax.set_xlim(-0.6, 1.6)
    ax.set_title("Quality at 40 Mbps", color=TEXT, fontsize=15, pad=14, loc="left")
    for bar, value in zip(bars, values):
        ax.text(
            bar.get_x() + bar.get_width() / 2,
            value + 0.18,
            f"{value:.2f}",
            ha="center",
            va="bottom",
            color=TEXT,
            fontsize=13,
            fontweight="bold",
        )
    fig.suptitle(
        "Full screen · 1440p · 60 fps · ~40 Mbps",
        color=TEXT,
        fontsize=19,
        fontweight="bold",
        x=0.08,
        ha="left",
        y=0.90,
    )
    fig.text(
        0.08,
        0.82,
        "VMAF on the same source clip · higher is better · 0.12 points apart (within noise)",
        color=MUTED,
        fontsize=11.5,
        ha="left",
    )
    fig.savefig("assets/benchmarks/vmaf.png", facecolor=BG)
    plt.close(fig)


if __name__ == "__main__":
    cpu_charts()
    vmaf_chart()
    print("charts written to assets/benchmarks")
