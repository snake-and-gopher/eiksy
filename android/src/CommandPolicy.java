package com.snakeandgopher.eiksy.preview;

import java.util.*;

final class CommandPolicy {
    enum Decision { AUTO, CONFIRM, DENY }
    static final List<String> SAFE=Collections.unmodifiableList(Arrays.asList(
        "uptime","free","free -h","free -m","df","df -h","df -i","df -Th","uname -srm","uname -a",
        "uname -r","hostname","date","whoami","id","pwd","ls","ls -l","ls -la","ls -lah","lsblk",
        "nproc","lscpu","vmstat","vmstat 1 3","cat /proc/loadavg","cat /proc/meminfo","cat /etc/os-release",
        "ps -eo pid,comm,%cpu,%mem --sort=-%cpu","ps -eo pid,comm,%cpu,%mem --sort=-%mem",
        "ip addr show","ip a","ip -br addr","ip route","ip link show","ss -s","ss -lntu",
        "systemctl --failed --no-pager","systemctl is-system-running","journalctl --disk-usage"));
    static boolean safe(String cmd){
        return SAFE.contains(cmd)||cmd.matches("systemctl is-active [A-Za-z0-9][A-Za-z0-9_.@-]{0,80}")
            || cmd.matches("systemctl status [A-Za-z0-9][A-Za-z0-9_.@-]{0,80} --no-pager")
            || cmd.matches("journalctl -u [A-Za-z0-9][A-Za-z0-9_.@-]{0,80} -n [1-9][0-9]? --no-pager");
    }
    static Decision decide(String cmd,boolean auto,String allow,String deny){
        if(cmd.length()>300||!SAFE.contains(cmd)&&!cmd.matches("[A-Za-z0-9][A-Za-z0-9_.+-]*( [A-Za-z0-9_./:@%,+-]+)*"))
            return Decision.DENY;
        String tool=cmd.split(" ")[0];
        if(Arrays.asList(deny.split("[,\\s]+")).contains(tool))return Decision.DENY;
        if(auto && safe(cmd) && (allow.trim().isEmpty()||Arrays.asList(allow.split("[,\\s]+")).contains(tool)))
            return Decision.AUTO;
        return Decision.CONFIRM;
    }
    enum Feedback { LOCAL, AUTO, REVIEW }
    static Feedback feedback(String cmd,boolean direct,boolean share){
        if(direct||!share)return Feedback.LOCAL;
        // Service status may include journal lines. Only is-active gives a bounded state.
        if(SAFE.contains(cmd)||(cmd.startsWith("systemctl is-active ")&&safe(cmd)))return Feedback.AUTO;
        return Feedback.REVIEW;
    }
    static String filtered(String output){
        output=output.replaceAll("[\\p{Cc}\\p{Cf}&&[^\\n\\t]]"," ");
        if(output.contains("PRIVATE KEY"))return "[private key material omitted]";
        return output.replaceAll("(?im)^.*(?:password|passwd|secret|token|api[_-]?key|authorization|cookie|bearer|://[^/ ]+@).*$","[redacted]")
            .replaceAll("[a-zA-Z0-9_+/=-]{32,}","[redacted]");
    }
}
