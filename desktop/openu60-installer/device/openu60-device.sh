#!/bin/sh
# Router-side half of the OpenU60 installer (Windows / macOS / Linux command-line tool).
# The installer pushes this file to /data/local/tmp/openu60-device.sh and runs one
# subcommand at a time, so the host never has to quote shell code through adb.
# Same steps as desktop/U60Toolkit/Resources/payload/u60.sh (the Mac app); keep them in sync.
# Files the installer has already pushed for "install": /data/local/tmp/openu60-new/*
set -u
NEW=/data/local/tmp/openu60-new

agent_running() {
    for d in /proc/[0-9]*; do
        [ "$(tr "\0" "\n" < $d/cmdline 2>/dev/null | head -1)" = /data/zte-agent ] && return 0
    done
    return 1
}

cmd_status() {
    echo "model=$(uci -q get zwrt_common_info.common_config.hardware_version)"
    echo "firmware=$(uci -q get zwrt_common_info.common_config.integrate_version)"
    echo "arch=$(uname -m)"
    [ -x /data/zte-agent ] && echo "agent=installed" || echo "agent=absent"
    agent_running && echo "agent_running=yes" || echo "agent_running=no"
    grep -q start_zte_agent.sh /etc/rc.local && echo "boot_hook=yes" || echo "boot_hook=no"
    ls /etc/rc.d 2>/dev/null | grep -q zte_dm && echo "fota=on" || echo "fota=off"
    grep -q "^export ZTE_AGENT_PASSWORD=" /data/local/tmp/start_zte_agent.sh 2>/dev/null && echo "password=set" || echo "password=none"
    # Long device names wrap the df line; "available" is always third from the end.
    echo "free_kb=$(df -k /data | awk 'END{print $(NF-2)}')"
}

cmd_identity() {
    uci get zwrt_common_info.common_config.integrate_version
    uci get zwrt_common_info.common_config.hardware_version
    cat /etc/adb_devid 2>/dev/null
    echo
    cat /proc/partitions; echo
    ls -l /dev/block/bootdevice/by-name/ 2>/dev/null; echo
    mount; echo
    df -h
}

cmd_disable_cloud() {
    for s in zte_dm zte_topsw_fota_result zte_smart_manage zte_topsw_get_brand scp_agent zte_cutoff_protect; do
        [ -x /etc/init.d/$s ] && { /etc/init.d/$s stop >/dev/null 2>&1; /etc/init.d/$s disable >/dev/null 2>&1; }
    done
    killall -q zte_dm zte_topsw_fota_result zte_smart_manage zte_topsw_get_brand scp_agent zte_cutoff_protect 2>/dev/null
    uci -q set zwrt_smart_mng.smart_mng.acc_effect_enable=0 && uci commit zwrt_smart_mng
    uci -q set zwrt_tr069.ManagementServer.PeriodicInformEnable=0; uci -q set zwrt_tr069.Switch.monitor_enable=0; uci commit zwrt_tr069
    cp -n /etc/config/zte_topsw_daemon.conf /data/zte_topsw_daemon.conf.orig 2>/dev/null
    sed -i -E "s/^(sync[[:space:]]+ALL[[:space:]]+(zte_dm|zte_topsw_fota_result))$/#\1/" /etc/config/zte_topsw_daemon.conf
    echo ok
}

cmd_stop_agent() {
    touch /tmp/zte-agent.stop
    for d in /proc/[0-9]*; do
        [ "$(tr "\0" "\n" < $d/cmdline 2>/dev/null | sed -n 2p)" = /data/local/tmp/zte-agent-run.sh ] && kill ${d#/proc/} 2>/dev/null
    done
    killall zte-agent 2>/dev/null
    for p in $(pgrep -f "ubus listen" 2>/dev/null); do kill $p 2>/dev/null; done
    for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
        netstat -ltn 2>/dev/null | grep -q ":9090 " || break
        sleep 1
    done
    echo ok
}

# Moves the files pushed to $NEW into place. The start script arrives as
# $NEW/start_zte_agent.sh only when the password changes; otherwise the old one stays.
cmd_place_files() {
    mkdir -p /data/local/tmp /data/openu60
    [ -f $NEW/zte-agent ] || { echo "missing zte-agent"; exit 1; }
    chmod 755 $NEW/zte-agent && mv $NEW/zte-agent /data/zte-agent || exit 1
    for f in zte-agent-run.sh wifi_uplink.sh wifi_uplink_dhcp.sh start_zte_agent.sh; do
        [ -f $NEW/$f ] && mv $NEW/$f /data/local/tmp/$f
    done
    if [ -f $NEW/openu60-screen ]; then
        mkdir -p /data/openu60/screen
        chmod 755 $NEW/openu60-screen && mv $NEW/openu60-screen /data/openu60/screen/openu60-screen
        echo "screen=installed"
    fi
    chmod 700 /data/local/tmp/start_zte_agent.sh /data/local/tmp/zte-agent-run.sh /data/local/tmp/wifi_uplink.sh /data/local/tmp/wifi_uplink_dhcp.sh 2>/dev/null
    rm -rf $NEW
    echo ok
}

cmd_boot_hooks() {
    # Older versions switched USB to debug mode at every boot. Debug is the firmware's factory
    # composition (stored as "factory") and drops the ECM network an iPhone uses for USB
    # tethering, so it is no longer kept on: the installer turns ADB on when it needs it.
    sed -i "/zwrt_bsp.usb set/d" /etc/rc.local
    grep -q "start_zte_agent.sh" /etc/rc.local || sed -i "/^exit 0/i sh /data/local/tmp/start_zte_agent.sh" /etc/rc.local
    grep -q "wifi_uplink.sh restore" /etc/rc.local || sed -i "/^exit 0/i (sleep 45; sh /data/local/tmp/wifi_uplink.sh restore) >/dev/null 2>&1 &" /etc/rc.local
    # The firmware weekly reboot runs on UTC (the router time zone), so it can land in the
    # middle of the day elsewhere; the agent supervisor and guards make it unnecessary.
    uci -q get zwrt_zte_mc.reboot_schedule >/dev/null && { uci set zwrt_zte_mc.reboot_schedule.reboot_schedule_enable=0; uci commit zwrt_zte_mc; }
    grep -q "start_zte_agent.sh" /etc/rc.local && echo ok
}

# Back to the firmware's normal USB mode ("user": network sharing for computers and iPhones)
# and drop the boot-time switch to debug mode. ADB goes away with it, so the switch runs
# detached a moment after this command has answered.
cmd_usb_normal() {
    sed -i "/zwrt_bsp.usb set/d" /etc/rc.local
    # setsid: a new session, so the switch survives adbd (and this shell) going away.
    setsid sh -c "sleep 2; ubus call zwrt_bsp.usb set '{\"mode\":\"user\"}'" </dev/null >/dev/null 2>&1 &
    echo ok
}

cmd_start() {
    rm -f /tmp/zte-agent.stop
    sh /data/local/tmp/start_zte_agent.sh >/dev/null 2>&1
    echo ok
}

cmd_uninstall() {
    cmd_stop_agent >/dev/null
    sed -i "/start_zte_agent.sh/d; /wifi_uplink.sh restore/d; /zwrt_bsp.usb set/d" /etc/rc.local
    sh /data/local/tmp/wifi_uplink.sh mode hotspot >/dev/null 2>&1
    for d in /proc/[0-9]*; do
        c=$(tr "\0" " " < $d/cmdline 2>/dev/null)
        case "$c" in "/data/openu60/screen/openu60-screen "*) kill ${d#/proc/};; esac
    done
    sleep 2
    pidof zte_topsw_devui >/dev/null || /etc/init.d/zte_topsw_devui start >/dev/null 2>&1
    rm -f /data/zte-agent /data/local/tmp/start_zte_agent.sh /data/local/tmp/zte-agent-run.sh /tmp/zte-agent.stop /data/openu60/screen/openu60-screen
    echo ok
}

# ---- diagnostics (installer menu 9) ---------------------------------------------------
# Read-only: prints what is needed to see why a router has no internet or no calls. Changes
# nothing on the router. Long identity numbers (IMEI, IMSI, ICCID, phone numbers) and MAC
# addresses are cut short in the sections that can hold them; Wi-Fi names and passwords,
# APN logins and SMS text are not read at all.
mask() {
    sed -E "s/([0-9]{5})[0-9]{5,}/\1*****/g; s/(([0-9A-Fa-f]{2}:){3})[0-9A-Fa-f]{2}:[0-9A-Fa-f]{2}:[0-9A-Fa-f]{2}/\1xx:xx:xx/g"
}
sec() { echo; echo "===== $* ====="; }
have() { command -v "$1" >/dev/null 2>&1; }
# Runs a command for at most $1 seconds where busybox has a usable "timeout"; plain otherwise.
TMO=no
lim() {
    t=$1; shift
    if [ "$TMO" = yes ]; then timeout "$t" "$@" 2>&1; else "$@" 2>&1; fi
}

cmd_diag() {
    timeout 1 true >/dev/null 2>&1 && TMO=yes
    echo "OpenU60 diagnostics v1"
    echo "router clock: $(date "+%F %T %Z")   uptime: $(cut -d" " -f1 /proc/uptime) s"
    echo "model=$(uci -q get zwrt_common_info.common_config.hardware_version)"
    echo "firmware=$(uci -q get zwrt_common_info.common_config.integrate_version)"
    echo "kernel=$(uname -r)"

    sec "agent"
    [ -x /data/zte-agent ] && echo "binary: present ($(wc -c < /data/zte-agent) bytes)" || echo "binary: ABSENT"
    agent_running && echo "process: running" || echo "process: NOT running"
    echo "status API:"
    vu_api GET /api/diag/status 8 | mask; echo

    sec "USB mode and boot hooks"
    echo "usb_op=$(cat /sys/class/android_usb/android0/usb_op 2>/dev/null)   uci mode=$(uci -q get zwrt_bsp_usb.mode.mode)"
    echo "rc.local lines of ours:"
    grep -n "start_zte_agent.sh\|wifi_uplink.sh\|zwrt_bsp.usb set\|^echo .*usb_op" /etc/rc.local

    sec "boot sync list and stopped services"
    lim 8 ubus -t 5 call zwrt_topsw_daemon.sync get_sync_info "{}"
    grep -n "sync" /etc/config/zte_topsw_daemon.conf 2>/dev/null | grep -v "^[0-9]*:####"
    for s in zte_dm zte_topsw_fota_result zte_smart_manage zte_topsw_get_brand scp_agent zte_cutoff_protect; do
        st=absent; [ -x /etc/init.d/$s ] && st=disabled
        ls /etc/rc.d 2>/dev/null | grep -q "[0-9]$s\$" && st=enabled
        pidof $s >/dev/null 2>&1 && st="$st, running"
        echo "$s: $st"
    done

    sec "SIM and network registration"
    lim 8 ubus -t 5 call zwrt_zte_mdm.api get_sim_info "{}" | mask
    lim 8 ubus -t 5 call zte_nwinfo_api nwinfo_get_netinfo "{}" | mask

    sec "data sessions (cid 1-4): enable, connect_status, interface"
    for c in 1 2 3 4; do
        echo "--- cid $c"
        lim 8 ubus -t 5 call zwrt_data get_wwaniface "{\"cid\":$c}"
    done
    echo "--- saved settings"
    uci -q show zwrt_data_commit.wwaniface1
    echo "apn_mode=$(uci -q get zwrt_zte_apn.apn.apn_mode) current_index=$(uci -q get zwrt_zte_apn.apn.current_index)"
    uci -q show zwrt_router.firewall | grep "nat_enable\|filter_enable\|filter_policy"

    sec "addresses and routes"
    ip -4 addr 2>&1
    ip -6 addr 2>&1 | grep -v "fe80::" | mask
    echo "--- ip rule"; ip rule 2>&1
    echo "--- main table"; ip -4 route 2>&1
    echo "--- other tables"; ip -4 route show table all 2>&1 | grep -v "table local\|table main\| lo " | head -60
    echo "--- ipv6 default"; ip -6 route 2>&1 | grep "default" | mask
    echo "ip_forward=$(cat /proc/sys/net/ipv4/ip_forward)"

    sec "DNS"
    echo "--- /etc/resolv.conf"; cat /etc/resolv.conf 2>&1
    for f in /tmp/resolv.conf /tmp/resolv.conf.auto /tmp/resolv.conf.d/resolv.conf.auto; do
        [ -f $f ] && { echo "--- $f"; cat $f; }
    done
    echo "--- /tmp/dnsmasq.d"; ls -l /tmp/dnsmasq.d 2>&1
    for f in /tmp/dnsmasq.d/*; do
        [ -f "$f" ] && { echo "--- $f ($(wc -l < "$f") lines)"; head -5 "$f"; }
    done
    echo "dnsmasq pid: $(pidof dnsmasq)"

    sec "firewall: our chain, then filter / nat / mangle rules"
    iptables -L openu60_data_off -v -n 2>&1
    ip6tables -L openu60_data_off -v -n 2>&1
    echo "--- filter (packet counters)"; iptables -L FORWARD -v -n 2>&1 | head -60
    echo "--- filter rules"; iptables -S 2>&1 | head -200
    echo "--- nat rules"; iptables -t nat -S 2>&1 | head -120
    echo "--- mangle rules"; iptables -t mangle -S 2>&1 | head -80
    echo "--- ip6 filter rules"; ip6tables -S 2>&1 | head -80
    if have nft; then echo "--- nft"; nft list ruleset 2>&1 | head -150; fi

    sec "interface counters"
    cat /proc/net/dev

    sec "reach the internet from the router itself"
    for h in 223.5.5.5 119.29.29.29 1.1.1.1; do
        echo "--- ping $h"; lim 8 ping -c 2 -W 2 $h | tail -3
    done
    echo "--- ping6 2400:3200::1"; lim 8 ping6 -c 2 -W 2 2400:3200::1 | tail -3
    for d in rmnet_data0 rmnet_data1 rmnet_data2; do
        [ -d /sys/class/net/$d ] && { echo "--- ping 223.5.5.5 via $d"; lim 8 ping -c 2 -W 2 -I $d 223.5.5.5 | tail -3; }
    done
    echo "--- name lookup, router resolver"; lim 10 nslookup www.baidu.com 127.0.0.1 | tail -6
    for ns in $(sed -n "s/^nameserver[[:space:]]*//p" /etc/resolv.conf 2>/dev/null | head -3) 223.5.5.5; do
        echo "--- name lookup via $ns"; lim 10 nslookup www.baidu.com $ns | tail -4
    done
    if have curl; then
        echo "--- http://www.baidu.com"; curl -s -m 8 -o /dev/null -w "http %{http_code} in %{time_total}s from %{remote_ip}\n" http://www.baidu.com 2>&1
        echo "--- http by address (no DNS)"; curl -s -m 8 -o /dev/null -w "http %{http_code} in %{time_total}s\n" http://223.5.5.5/ 2>&1
        echo "--- https://www.apple.com"; curl -s -m 8 -o /dev/null -w "http %{http_code} in %{time_total}s\n" https://www.apple.com/library/test/success.html 2>&1
    fi
    echo "--- update sources"; [ -x /data/zte-agent ] && lim 25 /data/zte-agent update-check

    sec "calls: SMS-only lock values (read only) and IMS"
    if agent_running; then vu_api GET /api/modem/voice-unlock 20; echo
    elif [ -x /data/zte-agent ]; then lim 20 /data/zte-agent voice-unlock-status; fi
    uci -q show zwrt_voice.config
    echo "wms_ims_flag=$(uci -q get zwrt_wms.config.wms_ims_flag)"

    sec "agent log (this run)"
    tail -n 400 /tmp/zte-agent.log 2>&1 | mask
    sec "agent log (previous run)"
    tail -n 120 /tmp/zte-agent.prev.log 2>&1 | mask
    sec "wifi uplink log"
    tail -n 30 /tmp/wifi_uplink.log 2>&1 | mask

    sec "system log (last lines)"
    if have logread; then logread 2>&1 | tail -n 200 | mask; fi
    sec "kernel log (last lines)"
    dmesg 2>&1 | tail -n 60 | mask
    echo; echo "===== end ====="
}

# The agent's own API over loopback, with the token it leaves for on-device clients.
# $3 is a time limit in seconds for read-only calls (default 40).
vu_api() {
    case "${3:-}" in
        ""|*[!0-9]*) curl -s -m 40 -X "$1" "http://127.0.0.1:9090$2" -H "Authorization: Bearer $(cat /tmp/openu60-local.token 2>/dev/null)" \
            -H "Content-Type: application/json" ${3:+-d "$3"} ;;
        *) curl -s -m "$3" -X "$1" "http://127.0.0.1:9090$2" -H "Authorization: Bearer $(cat /tmp/openu60-local.token 2>/dev/null)" ;;
    esac
}

case "${1:-}" in
    status) cmd_status ;;
    identity) cmd_identity ;;
    disable-cloud) cmd_disable_cloud ;;
    stop-agent) cmd_stop_agent ;;
    place-files) cmd_place_files ;;
    boot-hooks) cmd_boot_hooks ;;
    start) cmd_start ;;
    uninstall) cmd_uninstall ;;
    usb-normal) cmd_usb_normal ;;
    # Voice unlock (China-market units, experimental): through the agent's local API.
    vu-status) vu_api GET /api/modem/voice-unlock ;;
    vu-on) vu_api PUT /api/modem/voice-unlock '{"enabled":true}' ;;
    vu-off) vu_api PUT /api/modem/voice-unlock '{"enabled":false}' ;;
    vu-log) vu_api GET /api/modem/voice-unlock/log ;;
    vu-agentlog) grep -h "voice-unlock" /tmp/zte-agent.prev.log /tmp/zte-agent.log 2>/dev/null | tail -200 ;;
    log) tail -20 /tmp/zte-agent.log 2>/dev/null ;;
    diag) cmd_diag 2>&1 ;;
    # The installer keeps an existing password on updates so paired phones stay signed in;
    # it needs it once to check that the new agent answers.
    password) sed -n "s/^export ZTE_AGENT_PASSWORD='\(.*\)'$/\1/p" /data/local/tmp/start_zte_agent.sh 2>/dev/null ;;
    *) echo "usage: $0 status|identity|disable-cloud|stop-agent|place-files|boot-hooks|start|uninstall|usb-normal|vu-status|vu-on|vu-off|vu-log|vu-agentlog|log|diag|password"; exit 2 ;;
esac
