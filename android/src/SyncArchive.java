package com.snakeandgopher.eiksy.preview;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.Arrays;
import java.util.Base64;
import javax.crypto.Cipher;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;
import org.bouncycastle.crypto.generators.Argon2BytesGenerator;
import org.bouncycastle.crypto.params.Argon2Parameters;

final class SyncArchive {
    static final int LIMIT=2*1024*1024;
    private static final String HEADER="EIKSY1.";
    static String crypt(String password,String data,boolean seal) throws Exception {
        if(password.codePointCount(0,password.length())<12 || password.getBytes(StandardCharsets.UTF_8).length>1024)
            throw new IOException("Use a sync passphrase of at least 12 characters.");
        if(data.length()>LIMIT)throw new IOException("Archive exceeds 2 MiB.");
        byte[] key=new byte[32],prefix=new byte[28],body;
        try{
            if(seal){
                new SecureRandom().nextBytes(prefix);
                body=data.getBytes(StandardCharsets.UTF_8);
            }else{
                if(!data.startsWith(HEADER))throw new IOException();
                byte[] raw=Base64.getDecoder().decode(data.substring(HEADER.length()));
                if(raw.length<44)throw new IOException();
                System.arraycopy(raw,0,prefix,0,28);
                body=Arrays.copyOfRange(raw,28,raw.length);
            }
            Argon2BytesGenerator generator=new Argon2BytesGenerator();
            generator.init(new Argon2Parameters.Builder(Argon2Parameters.ARGON2_id)
                .withVersion(Argon2Parameters.ARGON2_VERSION_13).withMemoryAsKB(32768)
                .withIterations(3).withParallelism(1).withSalt(Arrays.copyOf(prefix,16)).build());
            generator.generateBytes(password.getBytes(StandardCharsets.UTF_8),key);
            Cipher cipher=Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(seal?Cipher.ENCRYPT_MODE:Cipher.DECRYPT_MODE,new SecretKeySpec(key,"AES"),
                new GCMParameterSpec(128,prefix,16,12));
            cipher.updateAAD(HEADER.getBytes(StandardCharsets.UTF_8));
            byte[] result=cipher.doFinal(body);
            if(!seal)return new String(result,StandardCharsets.UTF_8);
            byte[] raw=Arrays.copyOf(prefix,28+result.length);
            System.arraycopy(result,0,raw,28,result.length);
            String archive=HEADER+Base64.getEncoder().encodeToString(raw);
            if(archive.length()>LIMIT)throw new IOException("Archive exceeds 2 MiB.");
            return archive;
        }catch(Exception failure){
            if(!seal)throw new IOException("Wrong passphrase or damaged .eiksy file.");
            throw failure;
        }finally{Arrays.fill(key,(byte)0);}
    }
}
