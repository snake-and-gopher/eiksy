package com.snakeandgopher.eiksy.preview;

import static com.snakeandgopher.eiksy.preview.CommandPolicy.*;

public class PolicyTest {
    public static void main(String[] args){
        for(String cmd:SAFE) assert decide(cmd,true,"","")==Decision.AUTO:cmd;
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
