package com.snakeandgopher.eiksy.preview;

import android.app.*;
import android.content.*;
import android.os.Bundle;
import android.os.Build;
import android.widget.FrameLayout;
import android.view.inputmethod.InputMethodManager;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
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
    private volatile Uri selected;
    private Remote downloadOwner,editorOwner;
    private String downloadPath;
    private TextFile editor;
    private volatile String target;
    private static final String HOME="file:///android_asset/index.html";

    @Override public void onCreate(Bundle state){
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        page=new WebView(this);
        page.setBackgroundColor(0xff10171f);
        // Resize the WebView itself. Padding inside WebView leaves the DOM viewport
        // behind the IME on edge-to-edge devices.
        FrameLayout root=new FrameLayout(this);
        root.addView(page);
        if(Build.VERSION.SDK_INT>=30){
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((v,insets)->{
                android.graphics.Insets safe=insets.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(safe.left,safe.top,safe.right,safe.bottom);
                return WindowInsets.CONSUMED;
            });
        } // Android 9 and 10 use adjustResize from the manifest.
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
        setContentView(root);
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
    private String describeKey(Uri uri){
        // SAF grants a document URI. Only the external storage provider exposes
        // a volume-relative path. Never interpret a provider URI as a file path.
        String location=uri.buildUpon().clearQuery().fragment(null).build().toString();
        if("com.android.externalstorage.documents".equals(uri.getAuthority())
                && DocumentsContract.isDocumentUri(this,uri)){
            String id=DocumentsContract.getDocumentId(uri);
            int split=id.indexOf(':');
            if(split>0){
                String volume=id.substring(0,split);
                location=("primary".equals(volume)?"Internal storage":volume)+"/"+id.substring(split+1);
            }
        }
        try(Cursor c=getContentResolver().query(uri,new String[]{OpenableColumns.DISPLAY_NAME},null,null,null)){
            if(c!=null && c.moveToFirst() && !c.isNull(0))return c.getString(0)+"\n"+location;
        }catch(RuntimeException ignored){ /* Some document providers omit metadata. */ }
        return location;
    }

    @Override protected void onActivityResult(int code,int result,Intent data){
        super.onActivityResult(code,result,data);
        if(code==2){
            Remote r=downloadOwner;
            String path=downloadPath;
            downloadOwner=null;
            downloadPath=null;
            if(r==null||r!=active)return;
            Uri uri=data==null?null:data.getData();
            if(result!=RESULT_OK||uri==null||!"content".equals(uri.getScheme())){
                emit(r,"fileStatus","Download cancelled.");
                return;
            }
            listings.execute(()->{
                if(r!=active)return;
                try{
                    try(InputStream in=r.files().get(TextFile.literal(path));
                        OutputStream out=getContentResolver().openOutputStream(uri,"wt")){
                        byte[] chunk=new byte[32768];
                        int n;
                        while((n=in.read(chunk))!=-1)out.write(chunk,0,n);
                    }
                    emit(r,"fileStatus","Download complete.");
                }catch(Exception e){emit(r,"fileStatus","Download failed. Local file may be incomplete.");}
            });
            return;
        }
        if(code!=1 || result!=RESULT_OK || data==null || data.getData()==null)return;
        Uri uri=data.getData();
        if(!"content".equals(uri.getScheme()))return;
        selected=uri;
        emit(null,"key",describeKey(uri));
    }

    private String connectionError(Throwable error,boolean useKey){
        if(error instanceof Remote.KeyError)return error.getMessage();
        if(error instanceof com.jcraft.jsch.JSchChangedHostKeyException)
            return "Host fingerprint changed or was not approved. Verify it before connecting.";
        if(error instanceof com.jcraft.jsch.JSchException){
            String message=String.valueOf(error.getMessage());
            if(message.startsWith("Auth fail") || message.startsWith("USERAUTH"))
                return useKey?"Server rejected the SSH key. Check username and authorized_keys."
                    :"Server rejected password authentication. Check username and password.";
            if(message.contains("Algorithm negotiation"))return "No compatible SSH algorithm on this server.";
        }
        return "SSH connection failed. Check host, port and network. "+error.getClass().getSimpleName();
    }

    @Override public void onBackPressed(){
        page.evaluateJavascript("goBack()",result->{
            if(!"true".equals(result) && !destroyed)super.onBackPressed();
        });
    }

    public final class Bridge {
        @JavascriptInterface public void keyboard(){
            runOnUiThread(()->{
                if(active==null || destroyed)return;
                page.requestFocus();
                page.post(()->{
                    if(active==null || destroyed)return;
                    if(Build.VERSION.SDK_INT>=30 && page.getWindowInsetsController()!=null)
                        page.getWindowInsetsController().show(WindowInsets.Type.ime());
                    else ((InputMethodManager)getSystemService(INPUT_METHOD_SERVICE))
                        .showSoftInput(page,0);
                });
            });
        }
        @JavascriptInterface public int fontSize(){
            return getPreferences(MODE_PRIVATE).getInt("font",11);
        }
        @JavascriptInterface public void setFontSize(int px){
            if(px>=8 && px<=22)getPreferences(MODE_PRIVATE).edit().putInt("font",px).apply();
        }
        @JavascriptInterface public String profiles(){
            JSONArray result=new JSONArray();
            for(Object row:getSharedPreferences("sessions",MODE_PRIVATE).getAll().values()){
                try{
                    JSONObject item=new JSONObject((String)row);
                    item.remove("secret");
                    item.remove("privateKey");
                    result.put(item);
                }catch(JSONException ignored){}
            }
            return result.toString();
        }
        private String scope(JSONObject p) throws JSONException {
            return new JSONArray().put("ssh").put(p.getString("id")).put(p.getString("host"))
                    .put(p.getInt("port")).put(p.getString("user")).put(p.getBoolean("useKey")).toString();
        }
        @JavascriptInterface public String profileSecret(String id){
            try{
                JSONObject p=new JSONObject(getSharedPreferences("sessions",MODE_PRIVATE).getString(id,""));
                return Secrets.open(scope(p),p.optString("secret"));
            }catch(Exception e){return null;}
        }
        @JavascriptInterface public boolean saveAI(String base,String model,String token){
            try{
                JSONObject settings=new JSONObject().put("base",base).put("model",model)
                    .put("token",Secrets.seal("ai:"+base,token));
                getPreferences(MODE_PRIVATE).edit().putString("ai",settings.toString()).apply();
                return true;
            }catch(Exception e){return false;}
        }
        @JavascriptInterface public String aiSettings(){
            try{
                JSONObject settings=new JSONObject(getPreferences(MODE_PRIVATE).getString("ai","{}"));
                return settings.put("token",Secrets.open("ai:"+settings.optString("base"),settings.optString("token"))).toString();
            }catch(Exception e){return "{}";}
        }
        @JavascriptInterface public String saveProfile(String id,String name,String host,int port,String user,boolean useKey,String secret,boolean rememberKey,boolean reuse){
            if(id.isEmpty())id=UUID.randomUUID().toString();
            try{
                JSONObject profile=new JSONObject().put("id",id).put("name",name).put("host",host)
                    .put("port",port).put("user",user).put("useKey",useKey);
                if(useKey && rememberKey){
                    byte[] key=loadKey(selected,reuse?id:"");
                    try{
                        profile.put("privateKey",Secrets.seal("key:"+id,Base64.getEncoder().encodeToString(key)));
                        String label=selected==null?storedProfile(id).getString("keyLabel"):describeKey(selected).split("\n")[0];
                        profile.put("keyLabel",label);
                    }finally{Arrays.fill(key,(byte)0);}
                }
                profile.put("secret",Secrets.seal(scope(profile),secret));
                getSharedPreferences("sessions",MODE_PRIVATE).edit().putString(id,profile.toString()).apply();
                return id;
            }catch(Exception e){return "";}
        }
        @JavascriptInterface public void deleteProfile(String id){
            getSharedPreferences("sessions",MODE_PRIVATE).edit().remove(id).apply();
        }

        private JSONObject storedProfile(String id) throws Exception {
            return new JSONObject(getSharedPreferences("sessions",MODE_PRIVATE).getString(id,""));
        }
        private byte[] loadKey(Uri document,String id) throws Exception {
            if(document!=null)return read(getContentResolver().openInputStream(document),65536);
            return Base64.getDecoder().decode(Secrets.open("key:"+id,storedProfile(id).getString("privateKey")));
        }
        @JavascriptInterface public void chooseKey(){
            runOnUiThread(()->startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"),1));
        }
        @JavascriptInterface public void forgetKey(){selected=null;}
        @JavascriptInterface public void connect(String host,int port,String user,String password,boolean useKey,int cols,int rows,boolean checkOnly,String savedKey){
            Uri document=useKey?selected:null;
            background.execute(()->{
                Remote r=null;
                byte[] key=null;
                try{
                    if(useKey){
                        if(document==null && savedKey.isEmpty()){finishSession(null,"Select a private key first.");return;}
                        try{
                            key=loadKey(document,savedKey);
                        }catch(Exception e){
                            finishSession(null,"Cannot read private key. Select it again (64 KiB max).");
                            return;
                        }
                    }
                    String address="["+host.toLowerCase(Locale.ROOT)+"]:"+port;
                    r=new Remote(host,port,user,password,useKey?key:null,fp->verify(address,fp));
                    if(key!=null)Arrays.fill(key,(byte)0);
                    synchronized(MainActivity.this){
                        if(active!=null || destroyed){r.close();return;}
                        active=r;
                        target=user+"@"+address;
                    }
                    if(checkOnly){
                        r.authenticate();
                        r.close();
                        finishSession(r,"Connection successful");
                        return;
                    }
                    InputStream out=r.connect(cols,rows);
                    selected=null;
                    emit(r,"open",target);
                    byte[] buf=new byte[8192];
                    int n;
                    while((n=out.read(buf))!=-1 && r==active)
                        emit(r,"output",Base64.getEncoder().encodeToString(Arrays.copyOf(buf,n)));
                    finishSession(r,"Disconnected");
                }catch(Exception | LinkageError e){
                    finishSession(r,connectionError(e,useKey));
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
        @JavascriptInterface public void download(String path){
            Remote r=active;
            runOnUiThread(()->{
                if(r==null||r!=active||downloadOwner!=null)return;
                downloadOwner=r;
                downloadPath=path;
                try{
                    startActivityForResult(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE).setType("application/octet-stream")
                        .putExtra(Intent.EXTRA_TITLE,path.substring(path.lastIndexOf('/')+1)),2);
                }catch(Exception e){
                    downloadOwner=null;
                    emit(r,"fileStatus","Cannot open the Android file picker.");
                }
            });
        }
        @JavascriptInterface public void editFile(String path){
            Remote r=active;
            listings.execute(()->{
                if(r==null||r!=active)return;
                try{
                    editor=new TextFile(r.files(),path);
                    editorOwner=r;
                    emit(r,"editor",editor.text);
                }catch(Exception e){emit(r,"fileStatus",e instanceof IOException?e.getMessage():"Cannot open file.");}
            });
        }
        @JavascriptInterface public void closeEditor(){
            listings.execute(()->{editor=null;editorOwner=null;});
        }
        @JavascriptInterface public void saveFile(String value){
            Remote r=active;
            listings.execute(()->{
                if(r==null||r!=active||editorOwner!=r||editor==null)return;
                try{
                    editor.save(r.files(),value);
                    emit(r,"saved","Saved on server.");
                }catch(Exception e){emit(r,"fileStatus",e instanceof IOException?e.getMessage():"Save failed. Check permissions.");}
            });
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
                    }else if(r==active)emit(r,"command","$ "+cmd+"\n"+r.runCheck(cmd));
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
