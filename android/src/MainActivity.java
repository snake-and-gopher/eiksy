package com.snakeandgopher.eiksy.preview;

import android.app.Activity;
import android.content.*;
import android.os.*;
import android.view.*;
import android.widget.FrameLayout;

public final class MainActivity extends Activity implements ServiceConnection {
    private SessionService service;
    private FrameLayout root;

    @Override public void onCreate(Bundle state){
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        root=new FrameLayout(this);
        if(Build.VERSION.SDK_INT>=30){
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((v,insets)->{
                android.graphics.Insets safe=insets.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(safe.left,safe.top,safe.right,safe.bottom);
                return WindowInsets.CONSUMED;
            });
        } // Android 9 and 10 use adjustResize from the manifest.
        setContentView(root);
        bindService(new Intent(this,SessionService.class),this,BIND_AUTO_CREATE);
    }
    @Override public void onServiceConnected(ComponentName name,IBinder binder){
        service=((SessionService.LocalBinder)binder).service();
        service.attach(this,root);
    }
    @Override public void onServiceDisconnected(ComponentName name){
        service=null;
        recreate();
    }
    @Override protected void onResume(){
        super.onResume();
        if(service!=null)service.refreshNotifications();
    }
    @Override public void onRequestPermissionsResult(int code,String[] permissions,int[] results){
        super.onRequestPermissionsResult(code,permissions,results);
        if(code==SessionService.NOTIFICATION_REQUEST && service!=null)service.refreshNotifications();
    }
    @Override protected void onDestroy(){
        if(service!=null)service.detach(this);
        unbindService(this);
        super.onDestroy();
    }
    @Override public void onBackPressed(){
        if(service!=null)service.back();
        else moveTaskToBack(true);
    }
    @Override protected void onActivityResult(int code,int result,Intent data){
        super.onActivityResult(code,result,data);
        if(service!=null)service.result(code,result,data);
    }
}
