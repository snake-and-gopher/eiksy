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
        assert !filtered("token=hidden").contains("hidden");
    }
}
