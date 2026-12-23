package com.snakeandgopher.eiksy.preview;

import android.app.*;
import android.content.*;
import android.os.Bundle;
import android.view.*;
import android.webkit.*;
import com.jcraft.jsch.ChannelSftp;
import org.json.*;
import java.io.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.atomic.AtomicBoolean;
import java.nio.charset.StandardCharsets;
import javax.net.ssl.HttpsURLConnection;
import java.net.URL;

public final class MainActivity extends Activity {
    private WebView page;
    private final ExecutorService background=Executors.newCachedThreadPool();
    private final ExecutorService writer=Executors.newSingleThreadExecutor();
    private final ExecutorService listings=Executors.newSingleThreadExecutor();
    private volatile Remote active;
    private volatile boolean destroyed;
    private volatile byte[] selected;
    private volatile String target;
    private static final String HOME="file:///android_asset/index.html";

    @Override public void onCreate(Bundle state){
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        page=new WebView(this);
        page.setBackgroundColor(0xff10171f);
        page.setOnApplyWindowInsetsListener((v,i)->{
            v.setPadding(i.getSystemWindowInsetLeft(),i.getSystemWindowInsetTop(),
                i.getSystemWindowInsetRight(),i.getSystemWindowInsetBottom());
            return i.consumeSystemWindowInsets();
        });
        WebSettings s=page.getSettings();
        s.setJavaScriptEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setBlockNetworkLoads(true);
        s.setSaveFormData(false);
        page.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        page.setWebViewClient(new WebViewClient(){
            @Override public boolean shouldOverrideUrlLoading(WebView v,WebResourceRequest r){return true;}
        });
        page.addJavascriptInterface(new Bridge(),"Eiksy");
        setContentView(page);
        page.loadUrl(HOME);
    }

    private void emit(Remote owner,String event,String value){
        runOnUiThread(()->{
            if(!destroyed && (owner==null || owner==active))
                page.evaluateJavascript("receive("+JSONObject.quote(event)+","+JSONObject.quote(value)+")",null);
        });
    }
    private void finishSession(Remote r,String reason){
        runOnUiThread(()->{
            if(active!=r)return;
            active=null;
            if(!destroyed){
                emit(null,"closed",reason);
                if(r!=null)background.execute(r::close);
            }
        });
    }
    @Override protected void onDestroy(){
        destroyed=true;
        Remote r=active;
        active=null;
        if(r!=null)background.execute(r::close);
        writer.shutdownNow();
        listings.shutdownNow();
        background.shutdown();
        page.removeJavascriptInterface("Eiksy");
        page.destroy();
        super.onDestroy();
    }

    private boolean confirm(String title,String text,String allow) throws Exception {
        CountDownLatch latch=new CountDownLatch(1);
        AtomicBoolean answer=new AtomicBoolean();
        runOnUiThread(()->{
            if(destroyed || isFinishing()){latch.countDown();return;}
            AlertDialog dialog=new AlertDialog.Builder(this).setTitle(title).setMessage(text)
                .setNegativeButton("Cancel",null).setPositiveButton(allow,(d,i)->answer.set(true)).create();
            dialog.setOnDismissListener(d->latch.countDown());
            dialog.show();
            page.postDelayed(dialog::dismiss,59000);
        });
        return latch.await(60,TimeUnit.SECONDS) && answer.get() && !destroyed;
    }
    private boolean verify(String address,String fingerprint){
        SharedPreferences pins=getSharedPreferences("host-keys",MODE_PRIVATE);
        String saved=pins.getString(address,null);
        if(saved!=null)return saved.equals(fingerprint);
        try{
            return confirm("Verify SSH host",address+"\n\n"+fingerprint+"\n\nCompare with a trusted fingerprint before connecting.","Trust host")
                && pins.edit().putString(address,fingerprint).commit();
        }catch(Exception e){return false;}
    }

    private static byte[] read(InputStream in,int limit) throws IOException {
        try(InputStream source=in; ByteArrayOutputStream out=new ByteArrayOutputStream()){
            byte[] buf=new byte[4096];
            int n;
            while((n=source.read(buf))!=-1){
                if(out.size()+n>limit)throw new IOException("Size limit exceeded");
                out.write(buf,0,n);
            }
            return out.toByteArray();
        }
    }
    @Override protected void onActivityResult(int code,int result,Intent data){
        super.onActivityResult(code,result,data);
        if(code!=1 || result!=RESULT_OK || data==null || data.getData()==null)return;
        try{
            if(!"content".equals(data.getData().getScheme()))throw new IOException();
            selected=read(getContentResolver().openInputStream(data.getData()),65536);
            emit(null,"key","Private key selected");
        }catch(Exception e){selected=null;emit(null,"key","Cannot read key (64 KiB max)");}
    }

    public final class Bridge {
        @JavascriptInterface public void chooseKey(){
            runOnUiThread(()->startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"),1));
        }
        @JavascriptInterface public void forgetKey(){selected=null;}
        @JavascriptInterface public void connect(String host,int port,String user,String password,boolean useKey,int cols,int rows){
            byte[] key=selected;
            selected=null;
            background.execute(()->{
                Remote r=null;
                try{
                    if(useKey && key==null)throw new IOException("Select a private key");
                    String address="["+host.toLowerCase(Locale.ROOT)+"]:"+port;
                    r=new Remote(host,port,user,password,useKey?key:null,fp->verify(address,fp));
                    synchronized(MainActivity.this){
                        if(active!=null || destroyed){r.close();return;}
                        active=r;
                        target=user+"@"+address;
                    }
                    InputStream out=r.connect(cols,rows);
                    emit(r,"open",target);
                    byte[] buf=new byte[8192];
                    int n;
                    while((n=out.read(buf))!=-1 && r==active)
                        emit(r,"output",Base64.getEncoder().encodeToString(Arrays.copyOf(buf,n)));
                    finishSession(r,"Disconnected");
                }catch(Exception | LinkageError e){
                    finishSession(r,"SSH failed. Check address, credentials and host fingerprint. "+e.getClass().getSimpleName());
                }finally{
                    if(key!=null)Arrays.fill(key,(byte)0);
                    if(r!=null)r.close();
                }
            });
        }
        @JavascriptInterface public void disconnect(){finishSession(active,"Disconnected");}
        @JavascriptInterface public void send(String data){
            Remote r=active;
            if(r!=null)writer.execute(()->{
                try{if(active==r)r.write(data);}catch(Exception e){finishSession(r,"Connection lost");}
            });
        }
        @JavascriptInterface public void resize(int cols,int rows){
            Remote r=active;
            if(r!=null)writer.execute(()->{if(active==r)r.resize(cols,rows);});
        }
        @JavascriptInterface public void list(String path){
            Remote r=active;
            if(r==null)return;
            listings.execute(()->{
                if(r!=active)return;
                try{
                    ChannelSftp s=r.files();
                    String dir=s.realpath(path);
                    JSONArray entries=new JSONArray();
                    String escaped=dir.replace("\\","\\\\").replace("*","\\*").replace("?","\\?");
                    for(ChannelSftp.LsEntry f:s.ls(escaped)){
                        String name=f.getFilename();
                        if(name.equals(".") || name.equals("..") || name.contains("/"))continue;
                        entries.put(new JSONArray().put(name).put(f.getAttrs().isDir()).put(f.getAttrs().getSize()));
                        if(entries.length()>=1000)break;
                    }
                    emit(r,"files",new JSONArray().put(dir).put(entries).toString());
                }catch(Exception e){emit(r,"fileError","Cannot open directory");}
            });
        }
        @JavascriptInterface public void ask(String base,String model,String token,String question){
            Remote r=active;
            if(r==null)return;
            background.execute(()->{
                try{
                    JSONObject message=askProvider(base,model,token,question);
                    JSONArray calls=message.optJSONArray("tool_calls");
                    if(calls==null || calls.length()==0){
                        emit(r,"answer",message.getString("content"));
                        return;
                    }
                    JSONObject fn=calls.getJSONObject(0).getJSONObject("function");
                    String cmd=new JSONObject(fn.getString("arguments")).getString("command");
                    if(calls.length()!=1 || !"diagnose".equals(fn.getString("name")) || !Remote.CHECKS.contains(cmd))
                        throw new IOException();
                    if(r!=active)return;
                    if(!confirm("Run diagnostic?",target+"\n\n"+cmd+"\n\nOutput stays on this device.","Run once")){
                        emit(r,"answer","Cancelled");
                    }else if(r==active)emit(r,"answer","$ "+cmd+"\n"+r.runCheck(cmd));
                }catch(Exception e){emit(r,"answer","Request failed. Check HTTPS endpoint, model, token and tool support.");}
            });
        }
    }

    private JSONObject askProvider(String base,String model,String token,String question) throws Exception {
        URL url=new URL(base.replaceAll("/+$","")+"/chat/completions");
        if(!url.getProtocol().equals("https") || url.getUserInfo()!=null || url.getQuery()!=null || url.getRef()!=null)
            throw new IOException();
        JSONObject arg=new JSONObject().put("type","string").put("enum",new JSONArray(Remote.CHECKS));
        JSONObject params=new JSONObject().put("type","object").put("properties",new JSONObject().put("command",arg))
            .put("required",new JSONArray().put("command"));
        JSONObject function=new JSONObject().put("name","diagnose").put("parameters",params);
        JSONArray messages=new JSONArray()
            .put(new JSONObject().put("role","system").put("content","You are Eiksy, an SSH assistant. Suggest one diagnostic when appropriate. Never claim to have run it."))
            .put(new JSONObject().put("role","user").put("content",question));
        JSONObject body=new JSONObject().put("model",model).put("messages",messages)
            .put("tools",new JSONArray().put(new JSONObject().put("type","function").put("function",function)));
        HttpsURLConnection conn=(HttpsURLConnection)url.openConnection();
        try{
            conn.setInstanceFollowRedirects(false);
            conn.setConnectTimeout(10000);
            conn.setReadTimeout(30000);
            conn.setRequestMethod("POST");
            conn.setDoOutput(true);
            conn.setRequestProperty("Content-Type","application/json");
            if(!token.isEmpty())conn.setRequestProperty("Authorization","Bearer "+token);
            try(OutputStream out=conn.getOutputStream()){out.write(body.toString().getBytes(StandardCharsets.UTF_8));}
            if(conn.getResponseCode()!=200)throw new IOException();
            return new JSONObject(new String(read(conn.getInputStream(),262144),StandardCharsets.UTF_8))
                .getJSONArray("choices").getJSONObject(0).getJSONObject("message");
        }finally{conn.disconnect();}
    }
}
