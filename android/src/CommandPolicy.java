package com.snakeandgopher.eiksy.preview;

import java.util.*;

final class CommandPolicy {
    enum Decision { AUTO, CONFIRM, DENY }
    static final Map<String,List<String>> TOOLS=new LinkedHashMap<>();
    static final List<String> SAFE=new ArrayList<>();
    private static final Set<String> diagnostic=new HashSet<>();

    static synchronized void load(java.io.InputStream source) throws java.io.IOException {
        try(java.io.BufferedReader in=new java.io.BufferedReader(new java.io.InputStreamReader(source,"UTF-8"))){
            if(!TOOLS.isEmpty())return;
            String line;
            while((line=in.readLine())!=null){
                String[] fields=line.split("\t");
                String pattern=fields[2], tool=pattern.split(" ")[0];
                List<String> rules=TOOLS.computeIfAbsent(tool,k->new ArrayList<>());
                if(fields[1].equals("ask"))continue;
                if(!fields[1].equals("review")&&!fields[1].equals("diagnostic"))
                    throw new java.io.IOException("Invalid agent policy");
                rules.add(pattern);
                SAFE.add(pattern);
                if(fields[1].equals("diagnostic"))diagnostic.add(pattern);
            }
        }
    }
    private static String rule(String cmd){
        String[] args=cmd.split(" ",-1);
        List<String> rules=TOOLS.get(args[0]);
        if(rules==null)return null;
        for(String pattern:rules){
            String[] words=pattern.split(" ");
            if(words.length!=args.length)continue;
            boolean match=true;
            for(int i=1;i<words.length;i++){
                if(words[i].equals("{unit}"))match=args[i].matches("[A-Za-z0-9][A-Za-z0-9_.@-]{0,80}");
                else if(words[i].equals("{count}"))match=args[i].matches("[1-9][0-9]?");
                else match=words[i].equals(args[i]);
                if(!match)break;
            }
            if(match)return pattern;
        }
        return null;
    }
    static boolean safe(String cmd){return rule(cmd)!=null;}
    static Decision decide(String cmd,boolean auto,String allow,String deny){
        if(cmd.length()>300||!cmd.matches("[A-Za-z0-9][A-Za-z0-9_.-]*( [A-Za-z0-9_./:@%,+=-]+)*"))
            return Decision.DENY;
        List<String> argv=Arrays.asList(cmd.split(" "));
        String tool=argv.get(0);
        if(!TOOLS.containsKey(tool)||argv.size()>33||Arrays.asList(deny.split("[,\\s]+")).contains(tool))
            return Decision.DENY;
        if(tool.equals("ip")&&!Collections.disjoint(argv,Arrays.asList("exec","-batch","-b")))
            return Decision.DENY;
        if(auto && safe(cmd) && (allow.trim().isEmpty()||Arrays.asList(allow.split("[,\\s]+")).contains(tool)))
            return Decision.AUTO;
        return Decision.CONFIRM;
    }
    enum Feedback { LOCAL, AUTO, REVIEW }
    static Feedback feedback(String cmd,boolean direct,boolean share){
        if(direct||!share)return Feedback.LOCAL;
        return diagnostic.contains(rule(cmd))?Feedback.AUTO:Feedback.REVIEW;
    }
    static String filtered(String output){
        output=output.replaceAll("[\\p{Cc}\\p{Cf}&&[^\\n\\t]]"," ");
        if(output.contains("PRIVATE KEY"))return "[private key material omitted]";
        return output.replaceAll("(?im)^.*(?:password|passwd|secret|token|api[_-]?key|authorization|cookie|bearer|://[^/ ]+@).*$","[redacted]")
            .replaceAll("[a-zA-Z0-9_+/=-]{32,}","[redacted]");
    }
}
