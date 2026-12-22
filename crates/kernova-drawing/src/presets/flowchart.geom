# Flowchart shapes.

shape flowChartInputOutput
text w/5,0,w*4/5,h
site 270 w*3/5,0
site 270 cx,0
site 180 w/10,cy
site 90 w*2/5,h
site 90 cx,h
site 0 w*9/10,cy
path
  M 0,h L w/5,0 w,0 w*4/5,h Z

shape flowChartPredefinedProcess
text w/8,0,w*7/8,h
path noline
  R 0,0,w,h
path fill:none
  M w/8,0 L w/8,h M w*7/8,0 L w*7/8,h
path fill:none
  R 0,0,w,h

shape flowChartInternalStorage
text w/8,h/8,w,h
path noline
  R 0,0,w,h
path fill:none
  M w/8,0 L w/8,h M 0,h/8 L w,h/8
path fill:none
  R 0,0,w,h

shape flowChartDocument
text 0,0,w,h*17322/21600
site 270 cx,0
site 180 0,cy
site 90 cx,h*20172/21600
site 0 w,cy
path box:21600,21600
  M 0,0 L 21600,0 21600,17322 C 10800,17322,10800,23922,0,20172 Z

shape flowChartMultidocument
text 0,h*3675/21600,w*18595/21600,h*20782/21600
site 270 cx,0
site 180 0,cy
site 90 cx,h*19890/21600
site 0 w,cy
path noline box:21600,21600
  M 0,20782 C 9298,23542,9298,18022,18595,18022 L 18595,3675 0,3675 Z
  M 1532,3675 L 1532,1815 20000,1815 20000,16252 C 19298,16252,18595,16352,18595,16352 L 18595,3675 Z
  M 2972,1815 L 2972,0 21600,0 21600,14392 C 20800,14392,20000,14467,20000,14467 L 20000,1815 Z
path fill:none box:21600,21600
  M 0,3675 L 18595,3675 18595,18022 C 9298,18022,9298,23542,0,20782 Z
  M 1532,3675 L 1532,1815 20000,1815 20000,16252 C 19298,16252,18595,16352,18595,16352
  M 2972,1815 L 2972,0 21600,0 21600,14392 C 20800,14392,20000,14467,20000,14467

shape flowChartTerminator
text w*1018/21600,h*3163/21600,w*20582/21600,h*18437/21600
path box:21600,21600
  M 3475,0 L 18125,0 A 3475,10800,270,180 L 3475,21600 A 3475,10800,90,180 Z

shape flowChartPreparation
text w/5,0,w*4/5,h
path
  M 0,cy L w/5,0 w*4/5,0 w,cy w*4/5,h w/5,h Z

shape flowChartManualInput
text 0,h/5,w,h
site 270 cx,h/10
site 180 0,h*6/10
site 90 cx,h
site 0 w,cy
path
  M 0,h/5 L w,0 w,h 0,h Z

shape flowChartManualOperation
text w/5,0,w*4/5,h
site 270 cx,0
site 180 w/10,cy
site 90 cx,h
site 0 w*9/10,cy
path
  M 0,0 L w,0 w*4/5,h w/5,h Z

shape flowChartPunchedCard
text 0,h/5,w,h
path
  M 0,h/5 L w/5,0 w,0 w,h 0,h Z

shape flowChartPunchedTape
text 0,h/5,w,h*4/5
site 270 cx,h/10
site 180 0,cy
site 90 cx,h*9/10
site 0 w,cy
path
  M 0,h/10 A w/4,h/10,180,-180 A w/4,h/10,180,180 L w,h*9/10
  A w/4,h/10,0,-180 A w/4,h/10,0,180 Z

shape flowChartSummingJunction
text ox,oy,w-ox,h-oy
sites oval
path noline
  E cx,cy,cx,cy
path fill:none
  M ox,oy L w-ox,h-oy M w-ox,oy L ox,h-oy
path fill:none
  E cx,cy,cx,cy

shape flowChartOr
text ox,oy,w-ox,h-oy
sites oval
path noline
  E cx,cy,cx,cy
path fill:none
  M cx,0 L cx,h M 0,cy L w,cy
path fill:none
  E cx,cy,cx,cy

shape flowChartCollate
text w/4,h/4,w*3/4,h*3/4
site 270 cx,0
site 90 cx,h
path
  M 0,0 L w,0 cx,cy w,h 0,h cx,cy Z

shape flowChartSort
text w/4,h/4,w*3/4,h*3/4
path noline
  M 0,cy L cx,0 w,cy cx,h Z
path fill:none
  M 0,cy L w,cy
path fill:none
  M 0,cy L cx,0 w,cy cx,h Z

shape flowChartExtract
text w/4,cy,w*3/4,h
site 270 cx,0
site 180 w/4,cy
site 90 cx,h
site 0 w*3/4,cy
path
  M 0,h L cx,0 w,h Z

shape flowChartMerge
text w/4,0,w*3/4,cy
site 270 cx,0
site 180 w/4,cy
site 90 cx,h
site 0 w*3/4,cy
path
  M 0,0 L w,0 cx,h Z

shape flowChartOfflineStorage
text w/4,0,w*3/4,cy
site 270 cx,0
site 180 w/4,cy
site 90 cx,h
site 0 w*3/4,cy
path noline
  M 0,0 L w,0 cx,h Z
path fill:none
  M w*2/5,h*4/5 L w*3/5,h*4/5
path fill:none
  M 0,0 L w,0 cx,h Z

shape flowChartOnlineStorage
text w/6,0,w*5/6,h
site 270 cx,0
site 180 0,cy
site 90 cx,h
site 0 w*5/6,cy
path
  M w/6,0 L w,0 A w/6,cy,270,-180 L w/6,h A w/6,cy,90,180 Z

shape flowChartMagneticTape
foot = cy + cy*(1 - round)
text ox,oy,w-ox,h-oy
sites oval
path
  M cx,h A cx,cy,90,90 A cx,cy,180,90 A cx,cy,270,90 A cx,cy,0,atan2(h,w) L w,foot w,h Z

shape flowChartMagneticDisk
text 0,h/3,w,h*5/6
site 270 cx,h/3
site 270 cx,0
site 180 0,cy
site 90 cx,h
site 0 w,cy
path noline
  M 0,h/6 A cx,h/6,180,180 L w,h*5/6 A cx,h/6,0,180 Z
path fill:none
  M w,h/6 A cx,h/6,0,180
path fill:none
  M 0,h/6 A cx,h/6,180,180 L w,h*5/6 A cx,h/6,0,180 Z

shape flowChartMagneticDrum
text w/6,0,w*2/3,h
site 270 cx,0
site 180 0,cy
site 90 cx,h
site 0 w*2/3,cy
site 0 w,cy
path noline
  M w/6,0 L w*5/6,0 A w/6,cy,270,180 L w/6,h A w/6,cy,90,180 Z
path fill:none
  M w*5/6,h A w/6,cy,90,180
path fill:none
  M w/6,0 L w*5/6,0 A w/6,cy,270,180 L w/6,h A w/6,cy,90,180 Z

shape flowChartDisplay
text w/6,0,w*5/6,h
path
  M 0,cy L w/6,0 w*5/6,0 A w/6,cy,270,180 L w/6,h Z

shape flowChartDelay
text 0,oy,w-ox,h-oy
path
  M 0,0 L cx,0 A cx,cy,270,180 L 0,h Z

shape flowChartAlternateProcess
c = ss/6
text c*round,c*round,w-c*round,h-c*round
path
  M 0,c A c,c,180,90 L w-c,0 A c,c,270,90 L w,h-c A c,c,0,90 L c,h A c,c,90,90 Z

shape flowChartOffpageConnector
text 0,0,w,h*4/5
path
  M 0,0 L w,0 w,h*4/5 cx,h 0,h*4/5 Z
