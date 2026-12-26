package com.snakeandgopher.eiksy.preview;

import static com.snakeandgopher.eiksy.preview.CommandPolicy.*;

public class PolicyTest {
    public static void main(String[] args) throws Exception {
        java.nio.file.Path root=java.nio.file.Paths.get("crates/eiksy-core/src/agent");
        load(java.nio.file.Files.newInputStream(root.resolve("policy.tsv")));
        for(String row:java.nio.file.Files.readAllLines(root.resolve("cases.tsv"))){
            String[] fields=row.split("\t");
            String cmd=fields[1];
            Decision d=decide(cmd,true,"","");
            String mode=d==Decision.DENY?"deny":d==Decision.CONFIRM?"ask":
                feedback(cmd,false,true)==Feedback.AUTO?"diagnostic":"review";
            assert fields[0].equals(mode):row;
        }
        for(String pattern:SAFE){
            String cmd=pattern.replace("{unit}","app.service").replace("{count}","10");
            assert decide(cmd,true,"","")==Decision.AUTO:cmd;
        }
        assert decide("uptime",false,"","")==Decision.CONFIRM;
        assert decide("df -h",true,"free, uptime","")==Decision.CONFIRM;
        assert decide("df -h",true,"df","df")==Decision.DENY;
        assert decide("systemctl restart app",true,"systemctl","")==Decision.CONFIRM;
        assert decide("systemctl status app --no-pager",true,"","")==Decision.AUTO;
        assert decide("uptime; date",true,"","")==Decision.DENY;
        assert decide("uptime\ndate",true,"","")==Decision.DENY;
        for(String cmd:new String[]{"uptime","systemctl status app --no-pager","journalctl -u app -n 20 --no-pager","ls /tmp"}){
            assert feedback(cmd,false,false)==Feedback.LOCAL;
            assert feedback(cmd,true,true)==Feedback.LOCAL;
        }
        assert feedback("uptime",false,true)==Feedback.AUTO;
        assert feedback("systemctl is-active app",false,true)==Feedback.AUTO;
        assert feedback("systemctl status app --no-pager",false,true)==Feedback.REVIEW;
        assert feedback("journalctl -u app -n 20 --no-pager",false,true)==Feedback.REVIEW;
        assert feedback("ls /tmp",false,true)==Feedback.REVIEW;
        assert filtered("a\u0000b\nc").equals("a b\nc");
        assert !filtered("token=hidden").contains("hidden");
    }
}
