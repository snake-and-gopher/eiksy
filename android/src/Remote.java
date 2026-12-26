package com.snakeandgopher.eiksy.preview;

import com.jcraft.jsch.*;
import java.io.*;
import java.util.*;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;

final class Remote implements Closeable {
    static final class KeyError extends IOException {
        private static final long serialVersionUID=1L;
        KeyError(String message){super(message);}
    }
    private static void unlock(JSch ssh,byte[] key,String password) throws KeyError {
        byte[] phrase=password.getBytes(StandardCharsets.UTF_8);
        try{
            ssh.addIdentity("selected key",key,null,null);
            Identity identity=ssh.getIdentityRepository().getIdentities().firstElement();
            if(!identity.isEncrypted())return;
            if(phrase.length==0)throw new KeyError("This private key requires a passphrase.");
            if(!identity.setPassphrase(phrase))
                throw new KeyError("Cannot unlock key. Check the passphrase and key format.");
        }catch(JSchException | RuntimeException e){
            throw new KeyError("Cannot open private key. Choose a supported private key, not a .pub file.");
        }finally{
            Arrays.fill(phrase,(byte)0);
        }
    }

    interface Trust {
        boolean verify(String fingerprint);
    }
    private final Session session;
    private volatile ChannelShell shell;
    private volatile OutputStream input;
    private volatile ChannelSftp files;
    private volatile boolean closed;

    Remote(String host, int port, String user, String password, byte[] key, Trust trust) throws Exception {
        if (!host.matches("[a-zA-Z0-9.:_-]+") || port<1 || port>65535 || user.trim().isEmpty())
            throw new IOException("Check host, port and username");
        JSch ssh = new JSch();
        if(key!=null)unlock(ssh,key,password);
        session = ssh.getSession(user,host,port);
        session.setConfig("StrictHostKeyChecking","yes");
        session.setConfig("PreferredAuthentications",key == null ? "password" : "publickey");
        session.setConfig("kex","curve25519-sha256,ecdh-sha2-nistp256,diffie-hellman-group14-sha256");
        session.setConfig("server_host_key","ssh-ed25519,ecdsa-sha2-nistp256,rsa-sha2-512,rsa-sha2-256");
        if (key == null) session.setPassword(password.getBytes(StandardCharsets.UTF_8));
        session.setHostKeyRepository(new HostKeyRepository() {
            public int check(String name, byte[] blob) {
                try {
                    byte[] digest=MessageDigest.getInstance("SHA-256").digest(blob);
                    String fp="SHA256:"+Base64.getEncoder().withoutPadding().encodeToString(digest);
                    return trust.verify(fp) ? OK : CHANGED;
                } catch(Exception e) { return CHANGED; }
            }
            public String getKnownHostsRepositoryID(){return "Android host pins";}
            public HostKey[] getHostKey(){return new HostKey[0];}
            public HostKey[] getHostKey(String host,String type){return getHostKey();}
            public void add(HostKey key,UserInfo info){}
            public void remove(String host,String type){}
            public void remove(String host,String type,byte[] key){}
        });
    }

    void authenticate() throws Exception {
        if (closed) throw new IOException("Disconnected");
        session.connect(20000);
        if (closed) {session.disconnect();throw new IOException("Disconnected");}
    }
    InputStream connect(int cols,int rows) throws Exception {
        authenticate();
        session.setServerAliveInterval(20000);
        shell=(ChannelShell)session.openChannel("shell");
        shell.setPtyType("xterm-256color",cols,rows,0,0);
        InputStream output=shell.getInputStream();
        input=shell.getOutputStream();
        shell.connect(12000);
        return output;
    }
    void write(String text) throws IOException {
        input.write(text.getBytes(StandardCharsets.UTF_8));
        input.flush();
    }
    void resize(int cols,int rows) {
        if(shell!=null && cols>0 && rows>0) shell.setPtySize(cols,rows,0,0);
    }
    ChannelSftp files() throws Exception {
        if(files==null || !files.isConnected()){
            files=(ChannelSftp)session.openChannel("sftp");
            files.connect(12000);
        }
        return files;
    }
    static final class Job {
        volatile boolean cancelled;
        volatile ChannelExec channel;
        volatile javax.net.ssl.HttpsURLConnection http;
        void cancel(){
            cancelled=true;
            ChannelExec c=channel;
            if(c!=null)c.disconnect();
            javax.net.ssl.HttpsURLConnection h=http;
            if(h!=null)h.disconnect();
        }
        void check() throws InterruptedException {
            if(cancelled)throw new InterruptedException();
        }
    }
    String execute(String cmd,int timeout,Job job) throws Exception {
        job.check();
        ChannelExec exec=(ChannelExec)session.openChannel("exec");
        job.channel=exec;
        try {
            exec.setCommand(cmd);
            ByteArrayOutputStream data=new ByteArrayOutputStream();
            OutputStream sink=new OutputStream(){
                public void write(int b){if(data.size()<16384)data.write(b);}
                public void write(byte[] buf,int off,int len){data.write(buf,off,Math.min(len,16384-data.size()));}
            };
            exec.setOutputStream(sink);
            exec.setErrStream(sink);
            job.check();
            long deadline=System.nanoTime()+timeout*1000000000L;
            exec.connect(Math.min(10000,timeout*1000));
            while(!exec.isClosed()&&data.size()<16384){
                job.check();
                if(System.nanoTime()>deadline)return data.toString("UTF-8")+"\n[timeout]";
                Thread.sleep(40);
            }
            job.check();
            return data.toString("UTF-8")+(data.size()>=16384?"\n[truncated]":"\nExit "+exec.getExitStatus());
        }finally{exec.disconnect();job.channel=null;}
    }
    public void close(){closed=true;session.disconnect();}
}
