#!/bin/bash
#
# OS-Signal Monitor for Nexus-Proxy v4.3
# Monitors: TX/RX Mbps, drops, softnet, retransmits, softirq, conntrack, FDs, sockets, TTFB
#

set -e

HOST="${1:-localhost}"
DURATION="${2:-180}"
INTERVAL="${3:-3}"
INTERFACE="${4:-eth0}"
METRICS_URL="http://${HOST}:5000/metrics"

OUTPUT_DIR="os_signals_$(date +%Y%m%d_%H%M%S)"
mkdir -p "$OUTPUT_DIR"

# CSV header
echo "ts,rx_mbps,tx_mbps,tx_drops,rx_drops,softnet_drops,tcp_rtx_delta,softirq_pct,conntrack_count,conntrack_max,conntrack_pct,open_fds,fd_limit,fd_pct,sock_estab,sock_tw,sock_orphan,ttfb_avg_ms,error_reset,error_timeout,error_503" > "$OUTPUT_DIR/os_signals.csv"

echo "╔══════════════════════════════════════════════════════════════════════════════════════════════════════╗"
echo "║  OS-SIGNAL MONITOR v4.3 - Run your stress test now!                                                  ║"
echo "╚══════════════════════════════════════════════════════════════════════════════════════════════════════╝"
echo ""
echo "📡 Metrics: $METRICS_URL | 🌐 Interface: $INTERFACE | ⏱️ Duration: ${DURATION}s | 📊 Interval: ${INTERVAL}s"
echo "📁 Output: $OUTPUT_DIR/"
echo ""

# Get initial limits for reference
FD_LIMIT=$(cat /proc/sys/fs/file-max 2>/dev/null || ulimit -n 2>/dev/null || echo 65535)
CONNTRACK_MAX=$(cat /proc/sys/net/netfilter/nf_conntrack_max 2>/dev/null || echo "N/A")

echo "📊 System Limits: FD_MAX=$FD_LIMIT | CONNTRACK_MAX=$CONNTRACK_MAX"
echo ""

# Two-line header for compactness
printf "%-5s | %-15s | %-17s | %-12s | %-16s | %-18s | %-14s | %-18s\n" \
    "TIME" "BANDWIDTH" "DROPS/SOFTNET" "TCP/SIRQ" "CONNTRACK" "FD/SOCKET" "TTFB" "ERRORS"
printf "%-5s | %-15s | %-17s | %-12s | %-16s | %-18s | %-14s | %-18s\n" \
    "" "RX/TX Mbps" "tx/rx/sn" "rtx/si%" "cnt/max %" "fd% est/tw/orp" "avg ms" "rst/tmo/503"
echo "------|-----------------|-------------------|--------------|------------------|--------------------|-----------------|-----------------"

# Initialize previous values
PREV_RX_BYTES=$(cat /sys/class/net/$INTERFACE/statistics/rx_bytes 2>/dev/null || echo 0)
PREV_TX_BYTES=$(cat /sys/class/net/$INTERFACE/statistics/tx_bytes 2>/dev/null || echo 0)
PREV_TX_DROPPED=$(cat /sys/class/net/$INTERFACE/statistics/tx_dropped 2>/dev/null || echo 0)
PREV_RX_DROPPED=$(cat /sys/class/net/$INTERFACE/statistics/rx_dropped 2>/dev/null || echo 0)
PREV_RTX=$(cat /proc/net/snmp 2>/dev/null | grep "^Tcp:" | tail -1 | awk '{print $12}' || echo 0)
PREV_SOFTNET_DROPS=0
if [ -f /proc/net/softnet_stat ]; then
    PREV_SOFTNET_DROPS=$(awk '{sum += strtonum("0x"$2)} END {print sum}' /proc/net/softnet_stat 2>/dev/null || echo 0)
fi

PREV_RESET=0
PREV_TIMEOUT=0
PREV_503=0

ELAPSED=0
SAMPLE=0

while [ $ELAPSED -lt $DURATION ]; do
    SAMPLE=$((SAMPLE + 1))
    TS=$(date +%H:%M:%S)
    
    # ========== BANDWIDTH (RX/TX Mbps) ==========
    CURR_RX_BYTES=$(cat /sys/class/net/$INTERFACE/statistics/rx_bytes 2>/dev/null || echo 0)
    CURR_TX_BYTES=$(cat /sys/class/net/$INTERFACE/statistics/tx_bytes 2>/dev/null || echo 0)
    
    RX_DELTA=$((CURR_RX_BYTES - PREV_RX_BYTES))
    TX_DELTA=$((CURR_TX_BYTES - PREV_TX_BYTES))
    
    RX_MBPS=$(echo "scale=0; $RX_DELTA * 8 / $INTERVAL / 1000000" | bc 2>/dev/null || echo 0)
    TX_MBPS=$(echo "scale=0; $TX_DELTA * 8 / $INTERVAL / 1000000" | bc 2>/dev/null || echo 0)
    
    PREV_RX_BYTES=$CURR_RX_BYTES
    PREV_TX_BYTES=$CURR_TX_BYTES
    
    # ========== DROPS (TX/RX queue drops) ==========
    CURR_TX_DROPPED=$(cat /sys/class/net/$INTERFACE/statistics/tx_dropped 2>/dev/null || echo 0)
    CURR_RX_DROPPED=$(cat /sys/class/net/$INTERFACE/statistics/rx_dropped 2>/dev/null || echo 0)
    
    TX_DROP_DELTA=$((CURR_TX_DROPPED - PREV_TX_DROPPED))
    RX_DROP_DELTA=$((CURR_RX_DROPPED - PREV_RX_DROPPED))
    
    PREV_TX_DROPPED=$CURR_TX_DROPPED
    PREV_RX_DROPPED=$CURR_RX_DROPPED
    
    # ========== SOFTNET DROPS ==========
    SOFTNET_DROPS=0
    if [ -f /proc/net/softnet_stat ]; then
        CURR_SOFTNET_DROPS=$(awk '{sum += strtonum("0x"$2)} END {print sum}' /proc/net/softnet_stat 2>/dev/null || echo 0)
        SOFTNET_DROPS=$((CURR_SOFTNET_DROPS - PREV_SOFTNET_DROPS))
        PREV_SOFTNET_DROPS=$CURR_SOFTNET_DROPS
    fi
    
    # ========== TCP RETRANSMITS ==========
    CURR_RTX=$(cat /proc/net/snmp 2>/dev/null | grep "^Tcp:" | tail -1 | awk '{print $12}' || echo 0)
    RTX_DELTA=$((CURR_RTX - PREV_RTX))
    PREV_RTX=$CURR_RTX
    
    # ========== SOFTIRQ % ==========
    SOFTIRQ_PCT=$(cat /proc/stat 2>/dev/null | head -1 | awk '{
        total = $2 + $3 + $4 + $5 + $6 + $7 + $8;
        softirq = $8;
        if (total > 0) printf "%.0f", (softirq / total * 100);
        else print "0";
    }' || echo 0)
    
    # ========== CONNTRACK (NAT connection tracking) ==========
    CONNTRACK_COUNT=$(cat /proc/sys/net/netfilter/nf_conntrack_count 2>/dev/null || echo 0)
    CONNTRACK_MAX_NOW=$(cat /proc/sys/net/netfilter/nf_conntrack_max 2>/dev/null || echo 1)
    if [ "$CONNTRACK_MAX_NOW" = "N/A" ] || [ "$CONNTRACK_MAX_NOW" = "0" ]; then
        CONNTRACK_PCT=0
    else
        CONNTRACK_PCT=$((CONNTRACK_COUNT * 100 / CONNTRACK_MAX_NOW))
    fi
    
    # ========== FILE DESCRIPTORS ==========
    # Count open FDs for nexus-proxy process
    NEXUS_PID=$(pgrep -f "nexus-proxy" | head -1 || echo "")
    if [ -n "$NEXUS_PID" ] && [ -d "/proc/$NEXUS_PID/fd" ]; then
        OPEN_FDS=$(ls -1 /proc/$NEXUS_PID/fd 2>/dev/null | wc -l)
        PROC_FD_LIMIT=$(cat /proc/$NEXUS_PID/limits 2>/dev/null | grep "Max open files" | awk '{print $4}')
        FD_PCT=$((OPEN_FDS * 100 / ${PROC_FD_LIMIT:-65535}))
    else
        OPEN_FDS=$(cat /proc/sys/fs/file-nr 2>/dev/null | awk '{print $1}' || echo 0)
        FD_PCT=$((OPEN_FDS * 100 / ${FD_LIMIT:-65535}))
        PROC_FD_LIMIT=$FD_LIMIT
    fi
    
    # ========== SOCKET SUMMARY (ss -s) ==========
    SS_OUTPUT=$(ss -s 2>/dev/null || echo "")
    SOCK_ESTAB=$(echo "$SS_OUTPUT" | grep -oP 'estab \K[0-9]+' | head -1 || echo 0)
    SOCK_TW=$(echo "$SS_OUTPUT" | grep -oP 'timewait \K[0-9]+' | head -1 || echo 0)
    SOCK_ORPHAN=$(echo "$SS_OUTPUT" | grep -oP 'orphan \K[0-9]+' | head -1 || echo 0)
    
    # ========== TTFB from Prometheus ==========
    METRICS=$(curl -s --max-time 2 "$METRICS_URL" 2>/dev/null || echo "")
    
    TTFB_SUM=$(echo "$METRICS" | grep "^nexus_proxy_provider_ttfb_seconds_sum" | head -1 | awk '{print $2}')
    TTFB_COUNT=$(echo "$METRICS" | grep "^nexus_proxy_provider_ttfb_seconds_count" | head -1 | awk '{print $2}')
    
    TTFB_AVG_MS=0
    if [ -n "$TTFB_COUNT" ] && [ "$TTFB_COUNT" != "0" ]; then
        TTFB_AVG_MS=$(echo "$TTFB_SUM / $TTFB_COUNT * 1000" | bc -l 2>/dev/null | xargs printf "%.0f" 2>/dev/null || echo 0)
    fi
    
    # ========== ERROR TYPES from Prometheus ==========
    CURR_RESET=$(echo "$METRICS" | grep 'provider_errors_by_type_total.*upstream_reset' | awk '{sum+=$2} END{print sum+0}')
    CURR_TIMEOUT=$(echo "$METRICS" | grep 'provider_errors_by_type_total.*upstream_read_timeout' | awk '{sum+=$2} END{print sum+0}')
    CURR_503=$(echo "$METRICS" | grep 'provider_errors_by_type_total.*upstream_overloaded' | awk '{sum+=$2} END{print sum+0}')
    
    RESET_DELTA=$((${CURR_RESET:-0} - ${PREV_RESET:-0}))
    TIMEOUT_DELTA=$((${CURR_TIMEOUT:-0} - ${PREV_TIMEOUT:-0}))
    ERR_503_DELTA=$((${CURR_503:-0} - ${PREV_503:-0}))
    
    PREV_RESET=${CURR_RESET:-0}
    PREV_TIMEOUT=${CURR_TIMEOUT:-0}
    PREV_503=${CURR_503:-0}
    
    # ========== FORMAT OUTPUT ==========
    BW="${RX_MBPS}/${TX_MBPS}"
    DROPS="${TX_DROP_DELTA}/${RX_DROP_DELTA}/${SOFTNET_DROPS}"
    TCP_SIRQ="${RTX_DELTA}/${SOFTIRQ_PCT}%"
    CONN="${CONNTRACK_COUNT}/${CONNTRACK_MAX_NOW}"
    FD_SOCK="${FD_PCT}% ${SOCK_ESTAB}/${SOCK_TW}/${SOCK_ORPHAN:-0}"
    TTFB_STR="${TTFB_AVG_MS}"
    ERRS="+${RESET_DELTA}/+${TIMEOUT_DELTA}/+${ERR_503_DELTA}"
    
    # Color indicators for problems
    CONN_WARN=""
    FD_WARN=""
    DROP_WARN=""
    TTFB_WARN=""
    ERR_WARN=""
    
    if [ "$CONNTRACK_PCT" -gt 80 ]; then CONN_WARN="🔴"; fi
    if [ "$FD_PCT" -gt 80 ]; then FD_WARN="🔴"; fi
    if [ "$TX_DROP_DELTA" -gt 0 ] || [ "$RX_DROP_DELTA" -gt 0 ] || [ "$SOFTNET_DROPS" -gt 0 ]; then DROP_WARN="🔴"; fi
    if [ "${TTFB_AVG_MS:-0}" -gt 1000 ]; then TTFB_WARN="🔴"; elif [ "${TTFB_AVG_MS:-0}" -gt 500 ]; then TTFB_WARN="⚠️"; fi
    if [ "$RESET_DELTA" -gt 0 ] || [ "$TIMEOUT_DELTA" -gt 0 ] || [ "$ERR_503_DELTA" -gt 0 ]; then ERR_WARN="🔴"; fi
    
    printf "%-5s | %-15s | %s%-16s | %-12s | %s%-15s | %s%-17s | %s%-13s | %s%-16s\n" \
        "${ELAPSED}s" "$BW" "$DROP_WARN" "$DROPS" "$TCP_SIRQ" "$CONN_WARN" "$CONN ${CONNTRACK_PCT}%" "$FD_WARN" "$FD_SOCK" "$TTFB_WARN" "$TTFB_STR" "$ERR_WARN" "$ERRS"
    
    # Write to CSV
    echo "$TS,$RX_MBPS,$TX_MBPS,$TX_DROP_DELTA,$RX_DROP_DELTA,$SOFTNET_DROPS,$RTX_DELTA,$SOFTIRQ_PCT,$CONNTRACK_COUNT,$CONNTRACK_MAX_NOW,$CONNTRACK_PCT,$OPEN_FDS,$PROC_FD_LIMIT,$FD_PCT,$SOCK_ESTAB,$SOCK_TW,${SOCK_ORPHAN:-0},$TTFB_AVG_MS,$RESET_DELTA,$TIMEOUT_DELTA,$ERR_503_DELTA" >> "$OUTPUT_DIR/os_signals.csv"
    
    sleep $INTERVAL
    ELAPSED=$((ELAPSED + INTERVAL))
done

echo ""
echo "════════════════════════════════════════════════════════════════════════════════════════════════════════"
echo "📊 FINAL SUMMARY"
echo "════════════════════════════════════════════════════════════════════════════════════════════════════════"

# Final snapshot
FINAL_METRICS=$(curl -s --max-time 5 "$METRICS_URL" 2>/dev/null || echo "")

# TTFB Summary
FINAL_TTFB_SUM=$(echo "$FINAL_METRICS" | grep "^nexus_proxy_provider_ttfb_seconds_sum" | head -1 | awk '{print $2}')
FINAL_TTFB_COUNT=$(echo "$FINAL_METRICS" | grep "^nexus_proxy_provider_ttfb_seconds_count" | head -1 | awk '{print $2}')
if [ -n "$FINAL_TTFB_COUNT" ] && [ "$FINAL_TTFB_COUNT" != "0" ]; then
    FINAL_TTFB_AVG=$(echo "$FINAL_TTFB_SUM / $FINAL_TTFB_COUNT * 1000" | bc -l 2>/dev/null | xargs printf "%.0f" 2>/dev/null || echo 0)
    echo ""
    echo "📈 TTFB (Time to First Byte): avg=${FINAL_TTFB_AVG}ms (total HTTPS requests: ${FINAL_TTFB_COUNT})"
else
    echo ""
    echo "📈 TTFB: No data (v4.2+ required, or no HTTPS CONNECT requests)"
fi

# Conntrack/FD final state
echo ""
echo "🔧 Resource State:"
FINAL_CONNTRACK=$(cat /proc/sys/net/netfilter/nf_conntrack_count 2>/dev/null || echo "N/A")
FINAL_CONNTRACK_MAX=$(cat /proc/sys/net/netfilter/nf_conntrack_max 2>/dev/null || echo "N/A")
echo "   Conntrack: ${FINAL_CONNTRACK}/${FINAL_CONNTRACK_MAX}"

NEXUS_PID=$(pgrep -f "nexus-proxy" | head -1 || echo "")
if [ -n "$NEXUS_PID" ]; then
    FINAL_FDS=$(ls -1 /proc/$NEXUS_PID/fd 2>/dev/null | wc -l)
    FINAL_FD_LIMIT=$(cat /proc/$NEXUS_PID/limits 2>/dev/null | grep "Max open files" | awk '{print $4}')
    echo "   Nexus-Proxy FDs: ${FINAL_FDS}/${FINAL_FD_LIMIT}"
fi

# Socket summary
echo ""
echo "🔌 Socket Summary (ss -s):"
ss -s 2>/dev/null | grep -E "^TCP:|estab|timewait|orphan" | head -5

# Error summary
TOTAL_RESET=$(echo "$FINAL_METRICS" | grep 'provider_errors_by_type_total.*upstream_reset' | awk '{sum+=$2} END{print sum+0}')
TOTAL_TIMEOUT=$(echo "$FINAL_METRICS" | grep 'provider_errors_by_type_total.*upstream_read_timeout' | awk '{sum+=$2} END{print sum+0}')
TOTAL_503=$(echo "$FINAL_METRICS" | grep 'provider_errors_by_type_total.*upstream_overloaded' | awk '{sum+=$2} END{print sum+0}')
echo ""
echo "❌ Error Types (total during test):"
echo "   upstream_reset (conn closed):    $TOTAL_RESET"
echo "   upstream_read_timeout (no resp): $TOTAL_TIMEOUT"
echo "   upstream_overloaded (503):       $TOTAL_503"

echo ""
echo "📁 Data saved to: $OUTPUT_DIR/os_signals.csv"
echo ""
echo "════════════════════════════════════════════════════════════════════════════════════════════════════════"
echo "💡 INTERPRETATION GUIDE:"
echo "════════════════════════════════════════════════════════════════════════════════════════════════════════"
echo "  🔴 CONNTRACK >80%  → NAT table full! Increase nf_conntrack_max or reduce connections"
echo "  🔴 FD% >80%        → File descriptor limit! Increase LimitNOFILE in systemd"
echo "  🔴 DROPS >0        → Kernel dropping packets! Check buffers (net.core.rmem_max)"
echo "  🔴 TTFB >1000ms    → Upstream slow OR internal queueing"
echo "  🔴 upstream_reset  → IPRoyal closing connections (rate limit or overload)"
echo "  🔴 upstream_timeout→ IPRoyal not responding (overloaded)"
echo "  ⚠️ TIME_WAIT high  → Connections not reusing. Consider SO_REUSEADDR"
echo "  ⚠️ ORPHAN high     → Half-closed connections piling up"
echo ""
