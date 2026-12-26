package com.snakeandgopher.eiksy.preview;

import com.jcraft.jsch.ChannelSftp;
import com.jcraft.jsch.SftpATTRS;
import java.io.*;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.UUID;

// Accessed only on the session's serial SFTP executor.
final class TextFile {
    private static final int LIMIT=1024*1024;
    private final String path;
    private byte[] original;
    final String text;
    private final String newline;

    static String literal(String name){
        return name.replace("\\","\\\\").replace("*","\\*").replace("?","\\?");
    }
    private static byte[] read(ChannelSftp s,String path) throws Exception {
        SftpATTRS info=s.lstat(path);
        if(!info.isReg())throw new IOException("Only regular files can be edited.");
        if(info.getSize()>LIMIT)throw new IOException("Editor limit is 1 MiB. Use Download.");
        try(InputStream in=s.get(path); ByteArrayOutputStream out=new ByteArrayOutputStream()){
            byte[] buf=new byte[8192];
            int n;
            while((n=in.read(buf))!=-1){
                if(out.size()+n>LIMIT)throw new IOException("File too large.");
                out.write(buf,0,n);
            }
            return out.toByteArray();
        }
    }
    TextFile(ChannelSftp s,String name) throws Exception {
        path=literal(name);
        original=read(s,path);
        try{text=StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(original)).toString();}
        catch(java.nio.charset.CharacterCodingException e){throw new IOException("Not UTF-8 text. Use Download.");}
        if(text.indexOf(0)>=0)throw new IOException("Binary file. Use Download.");
        newline=text.contains("\r\n")?"\r\n":text.contains("\r")?"\r":"\n";
        String rest=text.replace(newline,"");
        if(rest.contains("\r")||rest.contains("\n"))throw new IOException("Mixed line endings. Use Download.");
    }
    void save(ChannelSftp s,String value) throws Exception {
        byte[] bytes=value.replace("\r\n","\n").replace("\n",newline).getBytes(StandardCharsets.UTF_8);
        if(bytes.length>LIMIT)throw new IOException("Editor limit is 1 MiB.");
        if(s.getExtension("posix-rename@openssh.com")==null)
            throw new IOException("Server does not support safe file replacement.");
        String tmp=path.substring(0,path.lastIndexOf('/')+1)+".eiksy-"+UUID.randomUUID();
        boolean created=false;
        try{
            SftpATTRS attr=s.lstat(path);
            if(!attr.isReg() || (attr.getPermissions()&07000)!=0 || (attr.getPermissions()&0200)==0)
                throw new IOException("Cannot safely replace this file.");
            s.put(new ByteArrayInputStream(new byte[0]),tmp);
            created=true;
            s.chmod(0600,tmp);
            SftpATTRS copy=s.lstat(tmp);
            if(copy.getUId()!=attr.getUId()||copy.getGId()!=attr.getGId())
                throw new IOException("Cannot preserve file ownership.");
            s.put(new ByteArrayInputStream(bytes),tmp);
            s.chmod(attr.getPermissions()&0777,tmp);
            if(!Arrays.equals(original,read(s,path)))
                throw new IOException("File changed on server. Reopen before saving.");
            s.rename(tmp,path);
            created=false;
            original=bytes;
        }finally{
            if(created)try{s.rm(tmp);}catch(Exception ignored){}
        }
    }
}
